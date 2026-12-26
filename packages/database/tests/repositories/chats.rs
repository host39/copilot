use bytes::Bytes;
use chrono::{DateTime, Utc};
use copilot_core::testing::FakeCipher;
use copilot_core::{
    AnswerDetails, Approval, ApprovedTool, BuiltinTool, CallDecision, CallId, Chat, ChatCursor,
    ChatFork, ChatId, ChatQuery, ChatRepository, ContextHash, Decision, DecisionScope, FileCopy,
    FileId, FileOwner, FileRepository, FinishReason, HistorySummary, HistorySummaryRepository,
    Measured, MediaType, MemoryId, Message, MessageId, MessageParts, MessageRange,
    MessageRepository, MessageStatus, Part, Persona, PersonaId, PersonaRepository, ReasoningLevel,
    Rendering, ReportOutcome, ReportPart, ResultContent, Routing, ScheduleId, ScheduleRepository,
    SealContext, SecretCipher, ServerOverride, SnapshotFile, SnapshotTool, Source, StoredFile,
    Tags, ToolAlias, ToolCallPart, ToolResultPart, ToolStatus, TurnContext, TurnContextRepository,
    Usage, UserId,
};
use copilot_database::{DbPool, PgStore};
use serde_json::json;

use crate::schedules::schedule;
use crate::{NOW, at, folded, model, server, store, updated_at, user};

async fn chat(store: &PgStore, owner: UserId) -> Chat {
    let chat = Chat::create(owner, PersonaId::first(owner), at(0));
    ChatRepository::insert(store, &chat).await.unwrap();
    chat
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn chats_round_trip_with_their_overrides_and_approvals(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let other = user(&store).await;
    let model = model(&store).await;
    let docs = server(&store, owner, "docs").await;
    let web = server(&store, owner, "web").await;

    let created = Chat::create(owner, PersonaId::first(owner), at(0))
        .with_model(Some(model.id()))
        .with_instructions("Be brief.")
        .with_reasoning(Some(ReasoningLevel::High))
        .with_builtin_tools(Some(vec![BuiltinTool::Schedules]))
        .with_tool_overrides(vec![
            ServerOverride {
                server_id: docs.id(),
                enabled: true,
            },
            ServerOverride {
                server_id: web.id(),
                enabled: false,
            },
        ])
        .approving(ApprovedTool {
            server_id: docs.id(),
            name: "search".to_owned(),
        })
        .with_tags(Some(
            Tags::parse(&["restricted".to_owned(), "team:a".to_owned()]).unwrap(),
        ));
    ChatRepository::insert(&store, &created).await.unwrap();
    assert_eq!(
        ChatRepository::get(&store, owner, created.id())
            .await
            .unwrap(),
        Some(created.clone())
    );
    assert_eq!(
        ChatRepository::get(&store, other, created.id())
            .await
            .unwrap(),
        None
    );

    // Settings changes replace the overrides, keep the approvals (they only grow), and never
    // move `updated_at` or `last_read_at`.
    let changed = created
        .clone()
        .titled_by("What is Rust?")
        .with_pinned(true)
        .with_builtin_tools(None)
        .with_tags(Some(Tags::default()))
        .with_tool_overrides(vec![ServerOverride {
            server_id: web.id(),
            enabled: true,
        }]);
    let changed = Chat::restore(copilot_core::ChatParts {
        approved_tools: Vec::new(),
        updated_at: at(50),
        last_read_at: Some(at(50)),
        ..changed.to_parts()
    });
    ChatRepository::update(&store, &changed).await.unwrap();
    let stored = ChatRepository::get(&store, owner, created.id())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.title(), "What is Rust?");
    assert!(stored.pinned());
    assert_eq!(stored.builtin_tools(), None);
    assert_eq!(
        stored.tags(),
        Some(&Tags::default()),
        "[] stays apart from null"
    );
    let inherited = Chat::restore(copilot_core::ChatParts {
        tags: None,
        ..stored.to_parts()
    });
    ChatRepository::update(&store, &inherited).await.unwrap();
    let reread = ChatRepository::get(&store, owner, created.id())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reread.tags(), None);
    assert_eq!(stored.tool_overrides(), changed.tool_overrides());
    assert_eq!(stored.approved_tools(), created.approved_tools());
    assert_eq!(stored.updated_at(), at(0));
    assert_eq!(stored.last_read_at(), Some(at(0)));

    ChatRepository::mark_read(&store, owner, created.id(), at(7))
        .await
        .unwrap();
    ChatRepository::mark_read(&store, other, created.id(), at(9))
        .await
        .unwrap();
    let stored = ChatRepository::get(&store, owner, created.id())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        stored.last_read_at(),
        Some(at(7)),
        "only the owner marks it read"
    );

    assert!(
        !ChatRepository::delete(&store, other, created.id())
            .await
            .unwrap()
    );
    assert!(
        ChatRepository::delete(&store, owner, created.id())
            .await
            .unwrap()
    );
    assert_eq!(
        ChatRepository::get(&store, owner, created.id())
            .await
            .unwrap(),
        None
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_stale_chat_update_keeps_later_approvals_and_skips_deleted_servers(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let docs = server(&store, owner, "docs").await;
    let web = server(&store, owner, "web").await;
    let created = Chat::create(owner, PersonaId::first(owner), at(0)).with_tool_overrides(vec![
        ServerOverride {
            server_id: docs.id(),
            enabled: true,
        },
        ServerOverride {
            server_id: web.id(),
            enabled: true,
        },
    ]);
    ChatRepository::insert(&store, &created).await.unwrap();
    // A rename reads the chat; then "Approve for this chat" saves an approval, and the web
    // server is deleted; then the rename writes what it read.
    let stale = created.clone().titled_by("Renamed");
    let search = ApprovedTool {
        server_id: docs.id(),
        name: "search".to_owned(),
    };
    ChatRepository::update(&store, &created.clone().approving(search.clone()))
        .await
        .unwrap();
    let fetch = ApprovedTool {
        server_id: web.id(),
        name: "fetch".to_owned(),
    };
    ChatRepository::update(&store, &created.clone().approving(fetch))
        .await
        .unwrap();
    assert!(
        copilot_core::ToolServerRepository::delete(&store, owner, web.id())
            .await
            .unwrap()
    );

    ChatRepository::update(&store, &stale).await.unwrap();
    let stored = ChatRepository::get(&store, owner, created.id())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.title(), "Renamed");
    assert_eq!(
        stored.approved_tools(),
        [search],
        "the approval stays; the deleted server's went with it"
    );
    assert_eq!(
        stored.tool_overrides(),
        [ServerOverride {
            server_id: docs.id(),
            enabled: true,
        }],
        "the deleted server is skipped, not a failed update"
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn approve_adds_approval_rows_only(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let other = user(&store).await;
    let docs = server(&store, owner, "docs").await;
    let gone = server(&store, owner, "gone").await;
    let theirs = server(&store, other, "theirs").await;
    let created = chat(&store, owner).await;
    // A rename saved after the decision read the chat stays.
    ChatRepository::update(&store, &created.clone().titled_by("Renamed"))
        .await
        .unwrap();
    assert!(
        copilot_core::ToolServerRepository::delete(&store, owner, gone.id())
            .await
            .unwrap()
    );
    let search = ApprovedTool {
        server_id: docs.id(),
        name: "search".to_owned(),
    };
    let tools = [
        search.clone(),
        ApprovedTool {
            server_id: gone.id(),
            name: "fetch".to_owned(),
        },
        ApprovedTool {
            server_id: theirs.id(),
            name: "read".to_owned(),
        },
    ];
    ChatRepository::approve(&store, owner, created.id(), &tools)
        .await
        .unwrap();
    ChatRepository::approve(&store, owner, created.id(), &tools)
        .await
        .unwrap();
    let stored = ChatRepository::get(&store, owner, created.id())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.title(), "Renamed", "nothing but approvals written");
    assert_eq!(
        stored.approved_tools(),
        [search],
        "once each; a deleted or foreign server is skipped"
    );

    let foreign = chat(&store, other).await;
    ChatRepository::approve(&store, owner, foreign.id(), &tools)
        .await
        .unwrap();
    let untouched = ChatRepository::get(&store, other, foreign.id())
        .await
        .unwrap()
        .unwrap();
    assert!(
        untouched.approved_tools().is_empty(),
        "another user's chat gets nothing"
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn decide_applies_each_decision_once(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let other = user(&store).await;
    let model = model(&store).await;
    let chat = chat(&store, owner).await;
    let docs = server(&store, owner, "docs").await;
    let call = |name: &str| ToolCallPart {
        id: CallId::generate(),
        provider_call_id: Some(format!("call_{name}")),
        server_id: Some(docs.id()),
        tool_name: name.to_owned(),
        alias: ToolAlias::restore(format!("docs__{name}")),
        arguments_raw: "{}".to_owned(),
        arguments: Some(json!({})),
        complete: true,
        approval: Approval::Pending,
        deny_reason: None,
    };
    let (search, delete) = (call("search"), call("delete"));
    let paused = Message::restore(MessageParts {
        status: MessageStatus::AwaitingApproval,
        finish_reason: Some(FinishReason::ToolCalls),
        parts: vec![
            Part::ToolCall(search.clone()),
            Part::ToolCall(delete.clone()),
        ],
        ..Message::assistant(owner, chat.id(), model.id(), model.provider_id(), at(1)).to_parts()
    });
    store.append(owner, &paused).await.unwrap();
    let decisions = [
        CallDecision {
            call_id: search.id,
            decision: Decision::Approve,
            scope: DecisionScope::Once,
            reason: None,
        },
        CallDecision {
            call_id: delete.id,
            decision: Decision::Deny,
            scope: DecisionScope::Once,
            reason: Some("Not now.".to_owned()),
        },
    ];

    assert!(
        !store.decide(other, paused.id(), &decisions).await.unwrap(),
        "another user's message is never decided"
    );
    // Two decisions at once: exactly one applies.
    let (first, second) = tokio::join!(
        store.decide(owner, paused.id(), &decisions),
        store.decide(owner, paused.id(), &decisions),
    );
    assert_eq!(
        [first.unwrap(), second.unwrap()]
            .iter()
            .filter(|applied| **applied)
            .count(),
        1
    );
    let history = store.history(owner, chat.id()).await.unwrap();
    let decided = &history[0];
    assert_eq!(decided.status(), MessageStatus::Complete);
    assert_eq!(
        *decided,
        paused.clone().decided(&decisions, decided.updated_at())
    );
    let approvals: Vec<(Approval, Option<&str>)> = decided
        .calls()
        .map(|call| (call.approval, call.deny_reason.as_deref()))
        .collect();
    assert_eq!(
        approvals,
        [
            (Approval::Approved, None),
            (Approval::Denied, Some("Not now."))
        ]
    );
    assert_eq!(
        updated_at(&store, owner, chat.id()).await,
        decided.updated_at(),
        "the chat moves with the decision"
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn recover_marks_streaming_messages_interrupted(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let model = model(&store).await;
    let chat = chat(&store, owner).await;
    let question = Message::user(
        owner,
        chat.id(),
        vec![Part::Text {
            text: "Hi".to_owned(),
        }],
        at(1),
    );
    store.append(owner, &question).await.unwrap();
    let streaming = Message::assistant(owner, chat.id(), model.id(), model.provider_id(), at(2));
    store.append(owner, &streaming).await.unwrap();
    let paused = Message::restore(MessageParts {
        status: MessageStatus::AwaitingApproval,
        ..Message::assistant(owner, chat.id(), model.id(), model.provider_id(), at(3)).to_parts()
    });
    store.append(owner, &paused).await.unwrap();

    assert_eq!(store.recover(at(9)).await.unwrap(), 1);
    let history = store.history(owner, chat.id()).await.unwrap();
    assert_eq!(history[1].status(), MessageStatus::Error);
    assert_eq!(history[1].error(), Some(copilot_core::INTERRUPTED));
    assert_eq!(history[1].updated_at(), at(9));
    assert_eq!(
        history[2].status(),
        MessageStatus::AwaitingApproval,
        "a paused answer stays valid"
    );
    assert_eq!(
        updated_at(&store, owner, chat.id()).await,
        at(3),
        "the chat does not move or turn unread"
    );
    assert_eq!(store.recover(at(10)).await.unwrap(), 0, "nothing left");

    // An answer saved `complete` whose calls were running when the process stopped.
    let calling = |chat: ChatId, seconds| {
        Message::restore(MessageParts {
            status: MessageStatus::Complete,
            finish_reason: Some(FinishReason::ToolCalls),
            parts: vec![Part::ToolCall(ToolCallPart {
                id: CallId::generate(),
                provider_call_id: Some("call_1".to_owned()),
                server_id: None,
                tool_name: "list_schedules".to_owned(),
                alias: ToolAlias::restore("list_schedules".to_owned()),
                arguments_raw: "{}".to_owned(),
                arguments: Some(json!({})),
                complete: true,
                approval: Approval::Auto,
                deny_reason: None,
            })],
            ..Message::assistant(owner, chat, model.id(), model.provider_id(), at(seconds))
                .to_parts()
        })
    };
    let stopped = self::chat(&store, owner).await;
    let mid_round = calling(stopped.id(), 4);
    store.append(owner, &mid_round).await.unwrap();
    // A schedule's report can follow it.
    let report = ReportPart {
        title: "News".to_owned(),
        chat_id: chat.id(),
        outcome: ReportOutcome::Done,
    };
    let report = Message::report(owner, stopped.id(), report, "Rain.".to_owned(), at(4));
    store.append(owner, &report).await.unwrap();
    let finished = self::chat(&store, owner).await;
    let answered = calling(finished.id(), 5);
    store.append(owner, &answered).await.unwrap();
    let results = Message::tool(owner, finished.id(), Vec::new(), at(6));
    store.append(owner, &results).await.unwrap();

    assert_eq!(store.recover(at(11)).await.unwrap(), 1);
    let history = store.history(owner, stopped.id()).await.unwrap();
    assert_eq!(
        history[0].status(),
        MessageStatus::Error,
        "Retry answers it"
    );
    assert_eq!(history[1].parts(), report.parts());
    assert_eq!(history[0].error(), Some(copilot_core::INTERRUPTED));
    let history = store.history(owner, finished.id()).await.unwrap();
    assert_eq!(
        history[0].status(),
        MessageStatus::Complete,
        "its calls have their results"
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn messages_keep_every_part_and_move_the_chat(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let other = user(&store).await;
    let model = model(&store).await;
    let chat = chat(&store, owner).await;
    let docs = server(&store, owner, "docs").await;

    let question = Message::user(
        owner,
        chat.id(),
        vec![Part::Text {
            text: "Find it".to_owned(),
        }],
        at(10),
    );
    store.append(owner, &question).await.unwrap();
    assert_eq!(updated_at(&store, owner, chat.id()).await, at(10));

    let call = CallId::generate();
    let started = Message::assistant(owner, chat.id(), model.id(), model.provider_id(), at(11));
    store.append(owner, &started).await.unwrap();
    let answered = Message::restore(MessageParts {
        status: MessageStatus::Complete,
        finish_reason: Some(FinishReason::ToolCalls),
        context_hash: Some(ContextHash::new([3; 32])),
        parts: vec![
            Part::Reasoning {
                text: "Searching".to_owned(),
            },
            Part::Text {
                text: "Let me look.".to_owned(),
            },
            Part::ToolCall(ToolCallPart {
                id: call,
                provider_call_id: Some("call_1".to_owned()),
                server_id: Some(docs.id()),
                tool_name: "search".to_owned(),
                alias: ToolAlias::restore("docs__search".to_owned()),
                arguments_raw: "{}".to_owned(),
                arguments: Some(json!({})),
                complete: true,
                approval: Approval::Auto,
                deny_reason: None,
            }),
        ],
        provider_state: Some(json!({"reasoning": "signed"})),
        usage: Some(Usage {
            input_tokens: Some(20),
            output_tokens: Some(5),
            cache_read_tokens: Some(16),
            ..Usage::default()
        }),
        details: Some(AnswerDetails {
            requested_model: Some("gpt-5".to_owned()),
            served_model: Some("gpt-5-2026-08".to_owned()),
            api_base: Some("https://litellm.example.com".to_owned()),
            tags: vec!["restricted".to_owned()],
            memories: vec![MemoryId::generate()],
            first_token_ms: Some(240),
            total_ms: Some(1_830),
            cost: Some(0.000_42),
            cost_estimated: false,
            routing: Routing {
                call_id: Some("call-7f3a".to_owned()),
                model_id: Some("deployment-2".to_owned()),
                api_base: Some("https://api.openai.com".to_owned()),
                model_group: Some("gpt-5".to_owned()),
                routed_to: Some("GPT-5 (EU)".to_owned()),
                attempted_fallbacks: Some(1),
                attempted_retries: Some(0),
                fallback_reason: None,
                overhead_ms: Some(3.5),
                duration_ms: Some(1_790.25),
            },
            sources: vec![Source {
                reference: "1a2b3c4d:14".to_owned(),
                file_id: FileId::generate(),
                name: "manual.pdf".to_owned(),
                part: 14,
                page: Some(3),
                heading: None,
                scanned: true,
            }],
        }),
        updated_at: at(12),
        ..started.to_parts()
    });
    MessageRepository::update(&store, owner, &answered)
        .await
        .unwrap();
    let results = Message::tool(
        owner,
        chat.id(),
        vec![ToolResultPart {
            call_id: call,
            status: ToolStatus::Ok,
            is_error: false,
            content: vec![
                ResultContent::Text("Found.".to_owned()),
                ResultContent::Image {
                    file_id: FileId::generate(),
                },
                ResultContent::File {
                    file_id: FileId::generate(),
                    name: "notes.md".to_owned(),
                },
            ],
            truncated: false,
        }],
        at(13),
    );
    store.append(owner, &results).await.unwrap();

    let history = store.history(owner, chat.id()).await.unwrap();
    assert_eq!(history, vec![question, answered, results], "ordered by seq");
    assert_eq!(updated_at(&store, owner, chat.id()).await, at(13));
    assert!(store.history(other, chat.id()).await.unwrap().is_empty());

    let id = history[1].id().uuid();
    let (text, state, details): (Vec<u8>, Vec<u8>, Vec<u8>) =
        sqlx::query_as("SELECT text_content, provider_state, details FROM messages WHERE id = $1")
            .bind(id)
            .fetch_one(store.pool())
            .await
            .unwrap();
    let open = |column, value: &[u8]| {
        let context = SealContext {
            table: "messages",
            column,
            row_id: id,
            user_id: owner,
        };
        FakeCipher::new().open(value, &context).unwrap()
    };
    assert_eq!(
        open("text_content", &text).expose(),
        b"Let me look.",
        "search reads the text parts"
    );
    let state: serde_json::Value =
        serde_json::from_slice(open("provider_state", &state).expose()).unwrap();
    assert_eq!(state["v"], 1);
    assert_eq!(state["provider_id"], json!(model.provider_id().uuid()));
    assert_eq!(state["model_id"], json!(model.id().uuid()));
    let details: serde_json::Value =
        serde_json::from_slice(open("details", &details).expose()).unwrap();
    assert_eq!(details["v"], 1);
    assert_eq!(details["routing"]["call_id"], "call-7f3a");
    let none: Option<Vec<u8>> = sqlx::query_scalar("SELECT details FROM messages WHERE id = $1")
        .bind(history[0].id().uuid())
        .fetch_one(store.pool())
        .await
        .unwrap();
    assert_eq!(none, None, "user messages have no details");
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn messages_are_written_only_for_their_owner(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let other = user(&store).await;
    let chat = chat(&store, owner).await;
    let message = Message::user(
        owner,
        chat.id(),
        vec![Part::Text {
            text: "Hi".to_owned(),
        }],
        at(1),
    );
    assert!(
        store.append(other, &message).await.is_err(),
        "a message of another user is refused"
    );
    let foreign = Message::user(
        other,
        chat.id(),
        vec![Part::Text {
            text: "Hi".to_owned(),
        }],
        at(1),
    );
    assert!(
        store.append(other, &foreign).await.is_err(),
        "the chat belongs to someone else (composite foreign key)"
    );
    store.append(owner, &message).await.unwrap();
    let edited = Message::restore(MessageParts {
        parts: vec![Part::Text {
            text: "Changed".to_owned(),
        }],
        ..message.to_parts()
    });
    assert!(
        MessageRepository::update(&store, other, &edited)
            .await
            .is_err()
    );
    assert_eq!(
        store.history(owner, chat.id()).await.unwrap(),
        vec![message]
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn snapshots_are_saved_once_per_hash(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let other = user(&store).await;
    let chat = chat(&store, owner).await;
    let docs = server(&store, owner, "docs").await;
    let context = TurnContext {
        hash: ContextHash::new([5; 32]),
        system: "Be brief.".to_owned(),
        memories: vec![MemoryId::generate()],
        tools: vec![SnapshotTool {
            alias: ToolAlias::restore("docs__search".to_owned()),
            server_id: Some(docs.id()),
            name: "search".to_owned(),
            description: "Search.".to_owned(),
            input_schema: json!({"type": "object"}),
        }],
        files: vec![SnapshotFile {
            file_id: FileId::generate(),
            sha256: [0; 32],
            rendering: Rendering::Deleted,
        }],
        summary: None,
        window_start_id: None,
        reasoning: Some(ReasoningLevel::Low),
    };
    TurnContextRepository::save(&store, owner, chat.id(), &context)
        .await
        .unwrap();
    let again = TurnContext {
        system: "Changed.".to_owned(),
        ..context.clone()
    };
    TurnContextRepository::save(&store, owner, chat.id(), &again)
        .await
        .unwrap();
    assert_eq!(
        TurnContextRepository::get(&store, owner, chat.id(), &context.hash)
            .await
            .unwrap(),
        Some(context.clone()),
        "insert-or-ignore by hash"
    );
    let created: DateTime<Utc> =
        sqlx::query_scalar("SELECT created_at FROM turn_contexts WHERE chat_id = $1")
            .bind(chat.id().uuid())
            .fetch_one(store.pool())
            .await
            .unwrap();
    assert_eq!(created, at(NOW), "from the store's clock");
    assert_eq!(
        TurnContextRepository::get(&store, other, chat.id(), &context.hash)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        TurnContextRepository::get(&store, owner, chat.id(), &ContextHash::new([6; 32]))
            .await
            .unwrap(),
        None
    );
}

/// A user message with `text` in `chat`, written at `at(seconds)`.
async fn say(store: &PgStore, owner: UserId, chat: ChatId, text: &str, seconds: i64) -> Message {
    let message = Message::user(
        owner,
        chat,
        vec![Part::Text {
            text: text.to_owned(),
        }],
        at(seconds),
    );
    store.append(owner, &message).await.unwrap();
    message
}

/// The ids of a page, in order.
fn ids(page: &copilot_core::Page<copilot_core::ChatSummary>) -> Vec<ChatId> {
    page.items.iter().map(|row| row.chat.id()).collect()
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn the_chat_list_pages_by_update_time_and_filters(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let other = user(&store).await;
    let model = model(&store).await;
    let persona = Persona::create(owner, "Research", at(0)).unwrap();
    PersonaRepository::insert(&store, &persona).await.unwrap();
    let daily = ScheduleId::new(schedule(&store, owner, model.id().uuid(), true).await);

    // Oldest first: with the first assistant, pinned in the persona, a schedule run, and two chats written at
    // the same instant (the id breaks the tie).
    let plain = chat(&store, owner).await;
    say(&store, owner, plain.id(), "first", 1).await;
    let pinned = Chat::create(owner, persona.id(), at(0)).with_pinned(true);
    ChatRepository::insert(&store, &pinned).await.unwrap();
    say(&store, owner, pinned.id(), "second", 2).await;
    let daily = ScheduleRepository::get(&store, owner, daily).await;
    let daily = daily.unwrap().expect("the schedule exists");
    let run = Chat::scheduled(
        ChatId::generate(),
        &daily,
        "Daily · 1 Jan".to_owned(),
        at(3),
    );
    let daily = daily.id();
    ChatRepository::insert(&store, &run).await.unwrap();
    let tied = [chat(&store, owner).await, chat(&store, owner).await];
    for chat in &tied {
        say(&store, owner, chat.id(), "tied", 4).await;
    }
    let foreign = chat(&store, other).await;
    say(&store, other, foreign.id(), "theirs", 9).await;

    let mut newest_first: Vec<ChatId> = tied.iter().map(Chat::id).collect();
    newest_first.sort_by_key(|id| std::cmp::Reverse(id.uuid()));
    newest_first.extend([run.id(), pinned.id(), plain.id()]);

    let mut seen = Vec::new();
    let mut cursor = None;
    loop {
        let page = ChatRepository::list(
            &store,
            owner,
            ChatQuery {
                cursor,
                limit: 2,
                ..ChatQuery::default()
            },
        )
        .await
        .unwrap();
        assert!(page.items.len() <= 2);
        seen.extend(ids(&page));
        match page.next {
            Some(next) => {
                let last = page.items.last().unwrap();
                assert_eq!(
                    next,
                    ChatCursor {
                        updated_at: last.chat.updated_at(),
                        id: last.chat.id(),
                    }
                );
                cursor = Some(next);
            }
            None => break,
        }
    }
    assert_eq!(seen, newest_first, "every chat once, newest first");

    let exact = ChatRepository::list(
        &store,
        owner,
        ChatQuery {
            limit: 5,
            ..ChatQuery::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(exact.items.len(), 5);
    assert_eq!(exact.next, None, "a full last page has no next");

    let filtered = |query: ChatQuery| {
        let store = store.clone();
        async move { ids(&ChatRepository::list(&store, owner, query).await.unwrap()) }
    };
    assert_eq!(
        filtered(ChatQuery {
            persona: Some(persona.id()),
            ..ChatQuery::default()
        })
        .await,
        vec![pinned.id()]
    );
    assert_eq!(
        filtered(ChatQuery {
            pinned: Some(true),
            ..ChatQuery::default()
        })
        .await,
        vec![pinned.id()]
    );
    assert_eq!(
        filtered(ChatQuery {
            schedule: Some(daily),
            ..ChatQuery::default()
        })
        .await,
        vec![run.id()]
    );
    assert_eq!(
        filtered(ChatQuery {
            scheduled: Some(true),
            ..ChatQuery::default()
        })
        .await,
        vec![run.id()]
    );
    let recent = filtered(ChatQuery {
        scheduled: Some(false),
        pinned: Some(false),
        ..ChatQuery::default()
    })
    .await;
    assert_eq!(recent.len(), 3, "the filters combine: {recent:?}");
    assert!(!recent.contains(&run.id()) && !recent.contains(&pinned.id()));
    assert!(
        filtered(ChatQuery {
            persona: Some(persona.id()),
            scheduled: Some(true),
            ..ChatQuery::default()
        })
        .await
        .is_empty()
    );
    assert_eq!(
        ids(&ChatRepository::list(&store, other, ChatQuery::default())
            .await
            .unwrap()),
        vec![foreign.id()],
        "only the caller's chats"
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn list_rows_flag_unread_chats_and_pending_approvals(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let model = model(&store).await;
    let row = |chat: ChatId| {
        let store = store.clone();
        async move {
            ChatRepository::list(&store, owner, ChatQuery::default())
                .await
                .unwrap()
                .items
                .into_iter()
                .find(|row| row.chat.id() == chat)
                .expect("listed")
        }
    };

    let opened = chat(&store, owner).await;
    let flags = row(opened.id()).await;
    assert!(!flags.unread, "a new chat is read at creation");
    assert!(!flags.awaiting_approval);
    say(&store, owner, opened.id(), "Hello", 5).await;
    assert!(row(opened.id()).await.unread, "changed since it was opened");
    ChatRepository::mark_read(&store, owner, opened.id(), at(5))
        .await
        .unwrap();
    assert!(!row(opened.id()).await.unread, "read at the last change");

    let unopened = Chat::restore(copilot_core::ChatParts {
        last_read_at: None,
        ..Chat::create(owner, PersonaId::first(owner), at(1)).to_parts()
    });
    ChatRepository::insert(&store, &unopened).await.unwrap();
    assert!(row(unopened.id()).await.unread, "never opened");

    let waiting = Message::restore(MessageParts {
        status: MessageStatus::AwaitingApproval,
        finish_reason: Some(FinishReason::ToolCalls),
        ..Message::assistant(owner, opened.id(), model.id(), model.provider_id(), at(6)).to_parts()
    });
    store.append(owner, &waiting).await.unwrap();
    assert!(row(opened.id()).await.awaiting_approval);
    let tool = Message::tool(owner, opened.id(), Vec::new(), at(7));
    store.append(owner, &tool).await.unwrap();
    assert!(
        row(opened.id()).await.awaiting_approval,
        "a tool message is not an answer"
    );
    let answered = Message::restore(MessageParts {
        status: MessageStatus::Complete,
        ..Message::assistant(owner, opened.id(), model.id(), model.provider_id(), at(8)).to_parts()
    });
    store.append(owner, &answered).await.unwrap();
    assert!(
        !row(opened.id()).await.awaiting_approval,
        "only the latest answer counts"
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn tail_changes_delete_later_messages_in_one_chat(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let other = user(&store).await;
    let neighbour = chat(&store, owner).await;
    let chat = chat(&store, owner).await;
    let first = say(&store, owner, chat.id(), "one", 1).await;
    let second = say(&store, owner, chat.id(), "two", 2).await;
    say(&store, owner, chat.id(), "three", 3).await;
    let kept = say(&store, owner, neighbour.id(), "elsewhere", 4).await;

    assert_eq!(
        store
            .delete_after(other, chat.id(), first.id(), &[])
            .await
            .unwrap(),
        0,
        "another user's call deletes nothing"
    );
    assert_eq!(
        store
            .delete_after(owner, chat.id(), kept.id(), &[])
            .await
            .unwrap(),
        0,
        "a message of another chat matches nothing"
    );
    assert_eq!(
        store
            .delete_after(owner, chat.id(), second.id(), &[])
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        store.history(owner, chat.id()).await.unwrap(),
        vec![first.clone(), second.clone()]
    );
    assert_eq!(
        updated_at(&store, owner, chat.id()).await,
        at(NOW),
        "a delete moves the chat on the store's clock"
    );

    let edited = Message::user(
        owner,
        chat.id(),
        vec![Part::Text {
            text: "two, edited".to_owned(),
        }],
        at(NOW + 1),
    );
    store
        .replace_tail(owner, chat.id(), second.id(), &edited, &[])
        .await
        .unwrap();
    assert_eq!(
        store.history(owner, chat.id()).await.unwrap(),
        vec![first.clone(), edited.clone()]
    );
    assert_eq!(updated_at(&store, owner, chat.id()).await, at(NOW + 1));
    assert_eq!(
        store.history(owner, neighbour.id()).await.unwrap(),
        vec![kept],
        "other chats keep their messages"
    );

    let foreign = Message::user(
        other,
        chat.id(),
        vec![Part::Text {
            text: "mine".to_owned(),
        }],
        at(NOW + 2),
    );
    assert!(
        store
            .replace_tail(other, chat.id(), first.id(), &foreign, &[])
            .await
            .is_err(),
        "the chat belongs to someone else"
    );
    assert_eq!(
        store.history(owner, chat.id()).await.unwrap(),
        vec![first, edited],
        "the failed replace rolled back its delete"
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn search_finds_title_and_message_words_by_prefix(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let other = user(&store).await;
    let notes =
        Chat::create(owner, PersonaId::first(owner), at(0)).titled_by("Rust ownership notes");
    ChatRepository::insert(&store, &notes).await.unwrap();
    let borrow = say(
        &store,
        owner,
        notes.id(),
        "The borrow checker\nenforces   ownership rules.",
        1,
    )
    .await;
    let long_text = format!(
        "{} the rustacean mascot is a crab {}",
        "words before ".repeat(40),
        "and words after ".repeat(40)
    );
    let long = say(&store, owner, notes.id(), &long_text, 2).await;
    let shopping = Chat::create(owner, PersonaId::first(owner), at(0)).titled_by("Groceries");
    ChatRepository::insert(&store, &shopping).await.unwrap();
    let bread = say(&store, owner, shopping.id(), "Buy rustic bread", 3).await;
    let foreign = Chat::create(other, PersonaId::first(other), at(0)).titled_by("Rust secrets");
    ChatRepository::insert(&store, &foreign).await.unwrap();
    say(&store, other, foreign.id(), "rust rust rust", 4).await;

    let hits = store.search(owner, "rust", 10).await.unwrap();
    assert_eq!(hits[0].chat_id, notes.id(), "the title first");
    assert_eq!(hits[0].message_id, None);
    assert_eq!(hits[0].snippet, "Rust ownership notes");
    let messages: Vec<_> = hits[1..].iter().map(|hit| hit.message_id).collect();
    assert_eq!(messages.len(), 2, "{hits:?}");
    assert!(messages.contains(&Some(long.id())) && messages.contains(&Some(bread.id())));
    assert!(
        hits.iter().all(|hit| hit.chat_id != foreign.id()),
        "only the caller's chats"
    );
    let crab = hits
        .iter()
        .find(|hit| hit.message_id == Some(long.id()))
        .unwrap();
    assert_eq!(crab.chat_title, "Rust ownership notes");
    assert!(
        crab.snippet.contains("rustacean mascot"),
        "{}",
        crab.snippet
    );
    assert!(crab.snippet.len() < 300, "the words around the match");

    let both = store.search(owner, "BORROW check", 10).await.unwrap();
    assert_eq!(both.len(), 1, "every word must match: {both:?}");
    assert_eq!(both[0].message_id, Some(borrow.id()));
    assert_eq!(
        both[0].snippet, "The borrow checker enforces ownership rules.",
        "one line"
    );
    let prefix = store.search(owner, "own", 10).await.unwrap();
    assert_eq!(prefix.len(), 2, "the title and one message: {prefix:?}");

    assert_eq!(store.search(owner, "rust", 1).await.unwrap().len(), 1);
    assert!(store.search(owner, "???", 10).await.unwrap().is_empty());
    assert!(store.search(owner, "crabs", 10).await.unwrap().is_empty());
    let syntax = store
        .search(owner, "rust & | ! <-> ( ' :*", 10)
        .await
        .unwrap();
    assert_eq!(syntax.len(), 3, "query syntax is plain text: {syntax:?}");
    assert!(
        store
            .search(other, "groceries", 10)
            .await
            .unwrap()
            .is_empty()
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn titles_and_saved_instructions_change_alone(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let other = user(&store).await;
    let chat = chat(&store, owner).await;
    // Settings saved by another request after the turn read the chat.
    let saved = ChatRepository::get(&store, owner, chat.id())
        .await
        .unwrap()
        .expect("the chat")
        .with_pinned(true)
        .with_instructions("Answer in French.");
    ChatRepository::update(&store, &saved).await.unwrap();

    assert!(!store.set_title(other, chat.id(), "Theirs").await.unwrap());
    assert!(
        store
            .set_title(owner, chat.id(), "hello race")
            .await
            .unwrap()
    );
    assert!(
        !store.set_title(owner, chat.id(), "Later").await.unwrap(),
        "only an untitled chat"
    );
    let read = ChatRepository::get(&store, owner, chat.id())
        .await
        .unwrap()
        .expect("the chat");
    assert_eq!(read.title(), "hello race");
    assert!(read.pinned(), "the settings saved meanwhile stay");
    assert_eq!(read.instructions(), "Answer in French.");

    assert!(
        !store
            .clear_instructions(owner, chat.id(), "Answer in German.")
            .await
            .unwrap(),
        "changed since they were saved"
    );
    assert!(
        store
            .clear_instructions(owner, chat.id(), "Answer in French.")
            .await
            .unwrap()
    );
    let read = ChatRepository::get(&store, owner, chat.id())
        .await
        .unwrap()
        .expect("the chat");
    assert_eq!(read.instructions(), "");
    assert!(read.pinned());
    assert_eq!(read.title(), "hello race");
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_fork_copies_messages_and_files_within_the_quota(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let source = chat(&store, owner).await;
    let measured = Measured {
        media_type: MediaType::Png,
        size_bytes: 4,
        sha256: [1; 32],
        token_estimate: 1,
        page_count: None,
    };
    let owned = FileOwner::Chat(source.id());
    let file = StoredFile::create(owner, owned, "shot.png", measured, at(0)).unwrap();
    assert!(
        store
            .create(&file, Bytes::from_static(b"data"), 100)
            .await
            .unwrap()
    );
    let forked = source.forked(at(1));
    let copy = FileId::generate();
    let part = Part::File {
        file_id: copy,
        name: "shot.png".to_owned(),
        media_type: "image/png".to_owned(),
    };
    let fork = ChatFork {
        messages: vec![
            Message::user(owner, forked.id(), vec![part], at(0)),
            Message::user(
                owner,
                forked.id(),
                vec![Part::Text {
                    text: "Next".to_owned(),
                }],
                at(0),
            ),
        ],
        context: Some(TurnContext {
            hash: ContextHash::new([3; 32]),
            system: "Be brief.".to_owned(),
            memories: vec![MemoryId::generate()],
            tools: Vec::new(),
            files: Vec::new(),
            summary: Some("Earlier, they said hi.".to_owned()),
            window_start_id: None,
            reasoning: None,
        }),
        files: vec![FileCopy {
            from: file.id(),
            to: copy,
        }],
        chat: forked.clone(),
    };
    assert!(
        !store.insert_fork(&fork, 7).await.unwrap(),
        "over the quota"
    );
    assert_eq!(
        ChatRepository::get(&store, owner, forked.id())
            .await
            .unwrap(),
        None
    );
    assert!(store.insert_fork(&fork, 8).await.unwrap());
    let fresh: bool = sqlx::query_scalar(
        "SELECT a.id <> b.id AND a.bytes_sealed <> b.bytes_sealed \
         FROM file_contents a JOIN file_contents b ON a.part = b.part \
         WHERE a.file_id = $1 AND b.file_id = $2",
    )
    .bind(file.id().uuid())
    .bind(copy.uuid())
    .fetch_one(store.pool())
    .await
    .unwrap();
    assert!(fresh, "the copy has its own sealing context");
    let stored = ChatRepository::get(&store, owner, forked.id())
        .await
        .unwrap();
    assert_eq!(stored, Some(forked.clone()), "`updated_at` is the fork's");
    assert_eq!(
        store.history(owner, forked.id()).await.unwrap(),
        fork.messages
    );
    let hash = ContextHash::new([3; 32]);
    assert_eq!(
        TurnContextRepository::get(&store, owner, forked.id(), &hash)
            .await
            .unwrap(),
        fork.context
    );
    assert!(
        ChatRepository::delete(&store, owner, source.id())
            .await
            .unwrap()
    );
    assert_eq!(
        store.content(owner, copy).await.unwrap(),
        Some(Bytes::from_static(b"data"))
    );
    let stored = ChatRepository::get(&store, owner, forked.id())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.forked_from_id(), None);
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_summary_lasts_as_long_as_the_message_it_goes_up_to(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let other = user(&store).await;
    let chat = chat(&store, owner).await;
    let text = |text: &str| {
        vec![Part::Text {
            text: text.to_owned(),
        }]
    };
    let first = Message::user(owner, chat.id(), text("Hi"), at(1));
    let second = Message::user(owner, chat.id(), text("And now?"), at(2));
    for message in [&first, &second] {
        store.append(owner, message).await.unwrap();
    }
    let summary = HistorySummary {
        chat_id: chat.id(),
        user_id: owner,
        through: second.id(),
        text: "They said hi.".to_owned(),
        model: "gpt-test".to_owned(),
        tokens: 4,
        source_tokens: 900,
        input_tokens: Some(1_000),
        output_tokens: None,
        duration_ms: 1_500,
        created_at: at(3),
    };
    let unknown = HistorySummary {
        through: MessageId::generate(),
        ..summary.clone()
    };
    assert!(
        !HistorySummaryRepository::save(&store, &folded(&unknown, &[]))
            .await
            .unwrap()
    );
    for text in ["Old.", "They said hi."] {
        let summary = HistorySummary {
            text: text.to_owned(),
            ..summary.clone()
        };
        assert!(
            HistorySummaryRepository::save(&store, &folded(&summary, &[]))
                .await
                .unwrap()
        );
    }
    let read = |user| HistorySummaryRepository::get(&store, user, chat.id());
    assert_eq!(read(owner).await.unwrap(), Some(summary.clone()));
    assert_eq!(read(other).await.unwrap(), None);
    assert!(
        !HistorySummaryRepository::delete(&store, other, chat.id())
            .await
            .unwrap()
    );

    store
        .delete_after(owner, chat.id(), first.id(), &[])
        .await
        .unwrap();
    assert_eq!(read(owner).await.unwrap(), None, "gone with its message");

    let shorter = HistorySummary {
        through: first.id(),
        ..summary
    };
    assert!(
        HistorySummaryRepository::save(&store, &folded(&shorter, &[]))
            .await
            .unwrap()
    );
    assert!(
        HistorySummaryRepository::delete(&store, owner, chat.id())
            .await
            .unwrap()
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_main_thread_is_one_and_follows_its_assistants_name(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let thread = chat(&store, owner).await;
    let home = PersonaRepository::get(&store, owner, thread.persona_id());
    let home = home.await.unwrap().unwrap();
    let main = Chat::main(&home, thread.created_at());
    ChatRepository::insert_main(&store, &main).await.unwrap();
    ChatRepository::insert_main(&store, &main).await.unwrap();

    for (wanted, id) in [(true, main.id()), (false, thread.id())] {
        let query = ChatQuery {
            main: Some(wanted),
            ..ChatQuery::default()
        };
        let page = ChatRepository::list(&store, owner, query).await.unwrap();
        assert_eq!(ids(&page), [id]);
    }

    let renamed = home.with_name("Luna").unwrap();
    PersonaRepository::update(&store, &renamed).await.unwrap();
    let title = |id| {
        let chat = ChatRepository::get(&store, owner, id);
        async { chat.await.unwrap().unwrap().title().to_owned() }
    };
    assert_eq!(title(main.id()).await, "Luna");
    assert_eq!(title(thread.id()).await, thread.title());
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_part_of_the_messages_is_the_one_the_core_names(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let model = model(&store).await;
    let (first, chat) = (chat(&store, owner).await, chat(&store, owner).await);
    for turn in 0..50 {
        // The other chat takes places in between.
        for id in [first.id(), chat.id()] {
            let text = Part::Text {
                text: turn.to_string(),
            };
            let question = Message::user(owner, id, vec![text], at(turn));
            store.append(owner, &question).await.unwrap();
        }
        let provider = model.provider_id();
        let answer = Message::assistant(owner, chat.id(), model.id(), provider, at(turn));
        store.append(owner, &answer).await.unwrap();
    }
    let all = store.history(owner, chat.id()).await.unwrap();
    let other = store.history(owner, first.id()).await.unwrap();
    let ids = [
        None,
        Some(all[0].id()),
        Some(all[31].id()),
        Some(all[70].id()),
        Some(other[20].id()),
    ];
    for before in ids {
        for from in ids {
            let range = MessageRange { before, from };
            let page = store.page(owner, chat.id(), range).await.unwrap();
            assert_eq!(page, range.of(all.clone()), "{range:?}");
        }
    }
    let foreign = user(&store).await;
    let page = store.page(foreign, chat.id(), MessageRange::default());
    assert!(page.await.unwrap().items.is_empty());
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn sealed_search_keeps_the_best_hit_across_row_and_byte_boundaries(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let chat = chat(&store, owner).await;
    let best = say(&store, owner, chat.id(), "orchard orchard orchard", 1).await;
    for at in 2..260 {
        say(&store, owner, chat.id(), "other words", at).await;
    }
    let large = format!("{}trees", " ".repeat(2 * 1024 * 1024));
    let large = say(&store, owner, chat.id(), &large, 260).await;
    let latest = say(&store, owner, chat.id(), "an orchard", 261).await;
    let hits = store.search(owner, "orch", 2).await.unwrap();
    assert_eq!(
        hits.iter().map(|hit| hit.message_id).collect::<Vec<_>>(),
        [Some(best.id()), Some(latest.id())]
    );
    assert_eq!(
        store.search(owner, "tree", 1).await.unwrap()[0].message_id,
        Some(large.id())
    );

    // A projection from another row cannot act as this message's search text.
    sqlx::query("UPDATE messages SET text_content = (SELECT text_content FROM messages WHERE id = $2) WHERE id = $1")
        .bind(latest.id().uuid()).bind(best.id().uuid()).execute(store.pool()).await.unwrap();
    assert!(store.search(owner, "orch", 2).await.is_err());
}
