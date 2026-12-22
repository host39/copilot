//! Device tool servers end to end: a scripted app holds the link and runs an MCP server (rmcp's
//! own, on a pipe) for every session the adapter opens, as the desktop app runs a program.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use copilot_core::{
    DEVICE_OFFLINE, DeviceLinks, NetworkScope, Target, ToolContent, ToolEndpoint, ToolHost,
    ToolServerId, UserId,
};
use copilot_mcp::{DeviceCommand, DeviceReply, DeviceStop, Devices, Gone, Limits, McpHost};
use copilot_security::{Purpose, clients};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorData,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler, ServiceExt};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, WriteHalf};
use tokio::sync::mpsc;
use uuid::Uuid;

const CALL: Duration = Duration::from_secs(10);

#[derive(Clone)]
struct Program;

impl ServerHandler for Program {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let Value::Object(schema) = json!({"type": "object"}) else {
            unreachable!("an object literal");
        };
        Ok(ListToolsResult::with_all_items(vec![
            Tool::new("echo", "Echoes text.", schema.clone()),
            Tool::new("hang", "Never answers.", schema),
        ]))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if request.name == "hang" {
            std::future::pending::<()>().await;
        }
        let text = request
            .arguments
            .as_ref()
            .and_then(|arguments| arguments.get("text"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        Ok(CallToolResult::success(vec![ContentBlock::text(format!("echo: {text}"))]).into())
    }
}

/// What the scripted app does when it is asked to start a program.
#[derive(Clone, Copy)]
enum Script {
    Serve,
    Refuse(DeviceStop),
    Silent,
}

/// Links as an app of `user` that runs `server` and answers by `script`; reports each session it
/// was asked to end. Aborting the task drops the link.
fn app(
    devices: &Arc<Devices>,
    user: UserId,
    server: ToolServerId,
    script: Script,
) -> (tokio::task::JoinHandle<()>, mpsc::UnboundedReceiver<Uuid>) {
    let mut link = devices.link(user, [server]);
    let devices = Arc::clone(devices);
    let (closed, closes) = mpsc::unbounded_channel();
    let task = tokio::spawn(async move {
        let id = link.id();
        let mut stdins: HashMap<Uuid, WriteHalf<DuplexStream>> = HashMap::new();
        while let Some(command) = link.next().await {
            match command {
                DeviceCommand::Open { session, server_id } => {
                    assert_eq!(server_id, server);
                    match script {
                        Script::Refuse(stop) => {
                            let reply = DeviceReply::Closed(stop);
                            devices
                                .deliver(user, id, session, reply)
                                .await
                                .expect("open");
                        }
                        Script::Silent => {}
                        Script::Serve => {
                            stdins.insert(session, serve(&devices, user, id, session));
                        }
                    }
                }
                DeviceCommand::Message { session, data } => {
                    if let Some(stdin) = stdins.get_mut(&session) {
                        stdin
                            .write_all(format!("{data}\n").as_bytes())
                            .await
                            .expect("the program reads");
                    }
                }
                DeviceCommand::Close { session } => {
                    stdins.remove(&session);
                    let _ = closed.send(session);
                }
            }
        }
    });
    (task, closes)
}

/// Runs [`Program`] on a pipe and posts each line it writes; returns its stdin.
fn serve(
    devices: &Arc<Devices>,
    user: UserId,
    link: Uuid,
    session: Uuid,
) -> WriteHalf<DuplexStream> {
    let (ours, theirs) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move {
        if let Ok(service) = Program.serve(tokio::io::split(theirs)).await {
            let _ = service.waiting().await;
        }
    });
    let (stdout, stdin) = tokio::io::split(ours);
    let devices = Arc::clone(devices);
    tokio::spawn(async move {
        let mut lines = BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let reply = DeviceReply::Message(line);
            if devices.deliver(user, link, session, reply).await.is_err() {
                return;
            }
        }
    });
    stdin
}

fn host() -> McpHost {
    let limits = Limits {
        stdio_start: Duration::from_millis(500),
        ..Limits::default()
    };
    McpHost::with_limits(clients(Purpose::Tools).expect("clients"), limits)
}

fn endpoint(user: UserId, server_id: ToolServerId) -> ToolEndpoint {
    ToolEndpoint {
        server_id,
        target: Target::Device(user),
        headers: None,
        tokens: None,
        protocol_version: None,
        network: NetworkScope::Public,
    }
}

fn ids() -> (UserId, ToolServerId) {
    (UserId::new(Uuid::now_v7()), ToolServerId::generate())
}

#[tokio::test]
async fn lists_and_calls_tools_over_the_link_and_ends_the_program() {
    let host = host();
    let (user, server) = ids();
    let (_app, mut closes) = app(&host.devices(), user, server, Script::Serve);
    let endpoint = endpoint(user, server);

    let listing = host.list(&endpoint).await.expect("listed");
    let names: Vec<&str> = listing
        .tools
        .iter()
        .map(|tool| tool.name.as_str())
        .collect();
    assert_eq!(names, ["echo", "hang"]);
    closes
        .recv()
        .await
        .expect("the listing's program was ended");

    let session = host.open(vec![endpoint]).await.expect("a session");
    for text in ["one", "two \u{2708}"] {
        let output = session
            .call(server, "echo", json!({ "text": text }), CALL)
            .await
            .expect("called");
        assert_eq!(output.content, [ToolContent::Text(format!("echo: {text}"))]);
    }
    assert!(closes.try_recv().is_err(), "one program for the whole run");
    session.close().await;
    closes.recv().await.expect("the run's program was ended");
}

#[tokio::test]
async fn a_call_fails_at_once_when_the_computer_goes_away() {
    let host = host();
    let (user, server) = ids();
    let (app, _closes) = app(&host.devices(), user, server, Script::Serve);
    let session = host
        .open(vec![endpoint(user, server)])
        .await
        .expect("a session");
    let call = session.call(server, "hang", json!({}), Duration::from_secs(60));
    let gone = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        app.abort();
    };
    let (called, ()) = tokio::time::timeout(CALL, async { tokio::join!(call, gone) })
        .await
        .expect("no wait for the call's own limit");
    called.expect_err("the program is gone");
    assert!(!host.devices().online(user, server));

    let error = host.list(&endpoint(user, server)).await.unwrap_err();
    assert_eq!(error.code(), DEVICE_OFFLINE);
}

#[tokio::test]
async fn says_why_a_program_did_not_start() {
    for (script, code, words) in [
        (
            Script::Refuse(DeviceStop::NotFound),
            "TOOL_SERVER_START",
            "was not found",
        ),
        (
            Script::Refuse(DeviceStop::Unknown),
            "TOOL_SERVER_START",
            "no longer has",
        ),
        (
            Script::Refuse(DeviceStop::Exited),
            "TOOL_SERVER_FAILED",
            "ended before",
        ),
        (Script::Silent, "TOOL_SERVER_TIMEOUT", "in time"),
    ] {
        let host = host();
        let (user, server) = ids();
        let (_app, _closes) = app(&host.devices(), user, server, script);
        let error = host.list(&endpoint(user, server)).await.unwrap_err();
        assert_eq!(error.code(), code, "{error}");
        assert!(error.to_string().contains(words), "{error}");
    }
}

#[tokio::test]
async fn a_link_belongs_to_its_user() {
    let devices = Arc::new(Devices::default());
    let (alice, server) = ids();
    let (bob, other) = ids();
    let link = devices.link(alice, [server]);
    assert!(devices.online(alice, server));
    assert!(!devices.online(bob, server));
    assert!(!devices.online(alice, other));
    let reply = DeviceReply::Message("{}".to_owned());
    for user in [alice, bob] {
        let refused = devices
            .deliver(user, link.id(), Uuid::new_v4(), reply.clone())
            .await;
        assert_eq!(refused, Err(Gone), "no such session");
    }
    let host_bob = endpoint(bob, server);
    let error = host().list(&host_bob).await.unwrap_err();
    assert_eq!(error.code(), DEVICE_OFFLINE);
    drop(link);
    assert!(!devices.online(alice, server));
}

#[tokio::test]
async fn one_link_too_many_ends_the_oldest() {
    let devices = Arc::new(Devices::default());
    let (user, first) = ids();
    let mut oldest = devices.link(user, [first]);
    let _others: Vec<_> = (0..copilot_core::shared::constants::DEVICE_LINKS_PER_USER)
        .map(|_| devices.link(user, [ToolServerId::generate()]))
        .collect();
    assert_eq!(oldest.next().await, None);
    assert!(!devices.online(user, first));
}
