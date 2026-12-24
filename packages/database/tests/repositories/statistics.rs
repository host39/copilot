use copilot_core::{
    AnswerDetails, AnswerTotals, Approval, CallId, Chat, ChatRepository, FullChat, HistorySummary,
    HistorySummaryRepository, Message, MessageParts, MessageRepository, MessageStatus, Model, Part,
    PastUsage, Persona, PersonaId, PersonaRepository, RetentionRepository, StatisticsRepository,
    ToolAlias, ToolCallPart, ToolResultPart, ToolStatus, Usage,
};
use copilot_database::DbPool;

use crate::{at, folded, model, store, user};

fn details(total_ms: Option<u32>, cost: Option<f64>) -> AnswerDetails {
    AnswerDetails {
        requested_model: Some("gpt".to_owned()),
        total_ms,
        cost,
        ..AnswerDetails::default()
    }
}

/// An answer of `model`, `seconds` after the start.
fn answer(
    chat: &Chat,
    model: &Model,
    seconds: i64,
    change: impl FnOnce(&mut MessageParts),
) -> Message {
    let (user, provider) = (chat.user_id(), model.provider_id());
    let mut parts =
        Message::assistant(user, chat.id(), model.id(), provider, at(seconds)).to_parts();
    parts.status = MessageStatus::Complete;
    parts.details = Some(details(Some(1_000), Some(0.25)));
    parts.usage = Some(Usage {
        input_tokens: Some(100),
        output_tokens: Some(10),
        ..Usage::default()
    });
    change(&mut parts);
    Message::restore(parts)
}

fn call(name: &str) -> ToolCallPart {
    ToolCallPart {
        id: CallId::generate(),
        provider_call_id: None,
        server_id: None,
        tool_name: name.to_owned(),
        alias: ToolAlias::restore(name.to_owned()),
        arguments_raw: "{}".to_owned(),
        arguments: None,
        complete: true,
        approval: Approval::Auto,
        deny_reason: None,
    }
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn answers_tools_and_full_chats_of_one_user_add_up(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let model = model(&store).await;

    let persona = Persona::create(owner, "Work", at(0)).unwrap();
    PersonaRepository::insert(&store, &persona).await.unwrap();
    let plain = Chat::create(owner, PersonaId::first(owner), at(0));
    let mut parts = Chat::create(owner, PersonaId::first(owner), at(0)).to_parts();
    parts.persona_id = persona.id();
    parts.caller_chat_id = Some(plain.id());
    parts.title = "Task".to_owned();
    let task = Chat::restore(parts);
    for chat in [&plain, &task] {
        ChatRepository::insert(&store, chat).await.unwrap();
    }

    let calls = [call("search"), call("search"), call("read")];
    let statuses = [ToolStatus::Timeout, ToolStatus::Denied, ToolStatus::Ok];
    let results = calls.iter().zip(statuses);
    let results = results.map(|(call, status)| ToolResultPart::skipped(call.id, status, "Done."));
    let results = Message::tool(owner, plain.id(), results.collect(), at(21));
    let mut messages = vec![
        answer(&plain, &model, 1, |_| ()),
        answer(&plain, &model, 20, |parts| {
            parts.parts = calls.iter().cloned().map(Part::ToolCall).collect();
        }),
        results,
        answer(&plain, &model, 22, |parts| {
            parts.status = MessageStatus::Error;
            parts.details = Some(details(Some(3_000), None));
            parts.usage = None;
        }),
        answer(&plain, &model, 23, |parts| {
            parts.status = MessageStatus::Streaming
        }),
    ];
    messages.push(answer(&task, &model, 24, |parts| {
        parts.details = Some(details(None, None));
        parts.usage = Some(Usage {
            input_tokens: Some(120_000),
            output_tokens: None,
            ..Usage::default()
        });
    }));
    for message in &messages {
        store.append(owner, message).await.unwrap();
    }

    let since = at(10);
    let mut groups = store.answers(owner, since).await.unwrap();
    groups.sort_by_key(|group| group.delegated);
    let expected = AnswerTotals {
        answers: 2,
        failed: 1,
        timed: 2,
        total_ms: 4_000,
        slowest_ms: 3_000,
        input_tokens: 100,
        output_tokens: 10,
        cost: 0.25,
    };
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].model.as_deref(), Some("gpt"));
    let home = (PersonaId::first(owner), "Copilot".to_owned());
    assert_eq!((&groups[0].persona, groups[0].totals), (&home, expected));
    let work = (persona.id(), "Work".to_owned());
    assert_eq!((&groups[1].persona, groups[1].delegated), (&work, true));
    assert_eq!(groups[1].totals.input_tokens, 120_000);
    assert_eq!(groups[1].totals.average_ms(), None);

    let tools = store.tool_calls(owner, since, 10).await.unwrap();
    let tools: Vec<_> = tools
        .iter()
        .map(|tool| (tool.name.as_str(), tool.calls, tool.failed))
        .collect();
    assert_eq!(tools, [("search", 2, 1), ("read", 1, 0)]);

    let full = store.full_chats(owner, since, 80, 10).await.unwrap();
    let expected = FullChat {
        id: task.id(),
        title: "Task".to_owned(),
        tokens: 120_000,
        window: 128_000,
    };
    assert_eq!(full, [expected]);
    assert!(
        store
            .full_chats(owner, since, 95, 10)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .full_chats(owner, at(25), 80, 10)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(store.answers(owner, at(25)).await.unwrap().is_empty());

    // The numbers stay when the messages go.
    store.recover(at(25)).await.unwrap();
    let count = async || {
        let mut groups = store.answers(owner, at(0)).await.unwrap();
        groups.sort_by_key(|group| group.delegated);
        (groups, store.tool_calls(owner, at(0), 10).await.unwrap())
    };
    let before = count().await;
    assert_eq!(before.0[0].totals.answers, 4);
    for chat in [plain.id(), task.id()] {
        let history = store.history(owner, chat).await.unwrap();
        let summary = HistorySummary {
            chat_id: chat,
            user_id: owner,
            through: history.last().unwrap().id(),
            text: "They searched.".to_owned(),
            model: "gpt".to_owned(),
            tokens: 4,
            source_tokens: 4,
            input_tokens: None,
            output_tokens: None,
            duration_ms: 1,
            created_at: at(26),
        };
        let saved = HistorySummaryRepository::save(&store, &folded(&summary, &[])).await;
        assert!(saved.unwrap());
        assert!(
            ChatRepository::close(&store, owner, chat, at(27))
                .await
                .unwrap()
        );
        let usage = PastUsage::of(&history);
        assert!(store.end(owner, chat, at(28), &usage).await.unwrap());
        assert!(store.history(owner, chat).await.unwrap().is_empty());
    }
    assert_eq!(count().await, before);
    assert!(store.answers(owner, at(26)).await.unwrap().is_empty());

    let other = user(&store).await;
    assert!(store.answers(other, since).await.unwrap().is_empty());
    assert!(store.tool_calls(other, since, 10).await.unwrap().is_empty());
    assert!(
        store
            .full_chats(other, since, 80, 10)
            .await
            .unwrap()
            .is_empty()
    );
}
