//! Services over one `MemoryStore` for the chat service tests.

use std::sync::Arc;

use serde_json::json;

use crate::domains::chat::context::{ContextHash, SnapshotTool, TurnContext};
use crate::domains::chat::entities::Chat;
use crate::domains::chat::message::{
    Approval, FinishReason, Message, MessageParts, MessageStatus, Part, ToolCallPart,
};
use crate::domains::chat::ports::{MessageRepository, TurnContextRepository};
use crate::domains::chat::service::{ChatRepositories, ChatService, NewChat};
use crate::domains::chat::turn::TurnInput;
use crate::domains::file::{FileLimits, FileService};
use crate::domains::project::ProjectService;
use crate::domains::provider::Connections;
use crate::domains::schedule::ScheduleService;
use crate::domains::tool::{NewToolServer, ToolAlias, ToolService};
use crate::ports::clock::Clock;
use crate::shared::actor::Actor;
use crate::shared::ids::{CallId, ModelId, ProviderId, ToolServerId};
use crate::shared::net::PrivateNetwork;
use crate::testing::{
    FakeCipher, FixedClock, MemoryStore, ScriptedToolHost, connect, connections, own_model,
    remote_model, remote_tool,
};

pub(super) struct Fixture {
    pub(super) chats: ChatService,
    pub(super) connections: Connections,
    pub(super) projects: ProjectService,
    pub(super) files: FileService,
    pub(super) schedules: ScheduleService,
    pub(super) tools: ToolService,
    pub(super) host: Arc<ScriptedToolHost>,
    pub(super) store: Arc<MemoryStore>,
    pub(super) clock: Arc<FixedClock>,
}

pub(super) fn fixture() -> Fixture {
    let clock = Arc::new(FixedClock::default());
    let store = Arc::new(MemoryStore::new(clock.clone()));
    let connections = connections();
    let host = Arc::new(ScriptedToolHost::new());
    let tools = ToolService::new(
        store.clone(),
        host.clone(),
        Arc::new(FakeCipher::new()),
        clock.clone(),
        PrivateNetwork::Admins,
    );
    Fixture {
        chats: ChatService::new(
            ChatRepositories::shared(store.clone()),
            tools.clone(),
            clock.clone(),
            connections.clone(),
        ),
        connections,
        projects: ProjectService::new(store.clone(), store.clone(), store.clone(), clock.clone()),
        files: FileService::new(
            store.clone(),
            store.clone(),
            store.clone(),
            store.clone(),
            clock.clone(),
            FileLimits::default(),
        ),
        schedules: ScheduleService::new(
            store.clone(),
            store.clone(),
            store.clone(),
            store.clone(),
            clock.clone(),
        ),
        tools,
        host,
        store,
        clock,
    }
}

/// A model of an OpenAI connection with the key `sk-1` that `caller` may use.
pub(super) async fn model(f: &Fixture, caller: &Actor) -> ModelId {
    let remote = remote_model("gpt-5.6-terra");
    own_model(&f.store, &f.connections, caller, remote).await
}

/// The connection stops offering its model, as when the provider dropped it.
pub(super) async fn drop_model(f: &Fixture) {
    connect(&f.store, &f.connections, "openai", &[]).await;
}

/// A standalone chat with a usable model.
pub(super) async fn chat(f: &Fixture, caller: &Actor) -> Chat {
    let model = model(f, caller).await;
    let input = NewChat {
        model_id: Some(model),
        ..NewChat::default()
    };
    f.chats.create(caller, input).await.unwrap()
}

/// A tool server listed with one `search` tool.
pub(super) async fn server(f: &Fixture, caller: &Actor) -> ToolServerId {
    let input = NewToolServer {
        name: "GitHub".to_owned(),
        url: "https://mcp.example.com/mcp".to_owned(),
        ..NewToolServer::default()
    };
    let server = f.tools.create(caller, input).await.unwrap();
    f.host.push_tools(vec![remote_tool("search")]);
    f.tools.test(caller, server.id()).await.unwrap();
    server.id()
}

pub(super) fn send(text: &str) -> TurnInput {
    TurnInput::Send {
        text: text.to_owned(),
        file_ids: Vec::new(),
        edit_from: None,
    }
}

fn call(name: &str, approval: Approval) -> ToolCallPart {
    ToolCallPart {
        id: CallId::generate(),
        provider_call_id: Some(format!("call_{name}")),
        server_id: Some(ToolServerId::generate()),
        tool_name: name.to_owned(),
        alias: ToolAlias::restore(format!("gh__{name}")),
        arguments_raw: "{}".to_owned(),
        arguments: Some(json!({})),
        complete: true,
        approval,
        deny_reason: None,
    }
}

/// What the engine leaves after a round that needs approval: an assistant message awaiting it,
/// with two pending calls (`search`, `delete`) and one `auto` call (`read`), and its saved
/// snapshot. Returns the message.
pub(super) async fn pause(f: &Fixture, caller: &Actor, chat: &Chat) -> Message {
    let hash = ContextHash::new([9; 32]);
    let snapshot = TurnContext {
        hash,
        system: "Be brief.".to_owned(),
        tools: ["delete", "read", "search"]
            .into_iter()
            .map(|name| SnapshotTool {
                alias: ToolAlias::restore(format!("gh__{name}")),
                server_id: None,
                name: name.to_owned(),
                description: String::new(),
                input_schema: json!({"type": "object"}),
            })
            .collect(),
        files: Vec::new(),
        memories: Vec::new(),
        summary: None,
        window_start_id: None,
        reasoning: None,
    };
    f.store
        .save(caller.user_id, chat.id(), &snapshot)
        .await
        .unwrap();
    let base = Message::assistant(
        caller.user_id,
        chat.id(),
        chat.model_id().unwrap(),
        ProviderId::of_key("other"),
        f.clock.now(),
    );
    let message = Message::restore(MessageParts {
        status: MessageStatus::AwaitingApproval,
        finish_reason: Some(FinishReason::ToolCalls),
        context_hash: Some(hash),
        provider_id: None,
        parts: vec![
            Part::ToolCall(call("search", Approval::Pending)),
            Part::ToolCall(call("delete", Approval::Pending)),
            Part::ToolCall(call("read", Approval::Auto)),
        ],
        ..base.to_parts()
    });
    f.store.append(caller.user_id, &message).await.unwrap();
    message
}
