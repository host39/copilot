//! What a review reads: the chats the user picked, written into a file of the review's own chat, so
//! the user sees exactly what the model got. The model gets no way to read more.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use bytes::Bytes;
use chrono::{DateTime, Utc};
use futures_util::stream::{self, StreamExt, TryStreamExt};
use sha2::{Digest, Sha256};

use crate::domains::chat::entities::Chat;
use crate::domains::chat::message::{Message, MessageStatus, Part, Role, ToolStatus};
use crate::domains::chat::ports::ChatQuery;
use crate::domains::chat::service::ChatService;
use crate::domains::file::{
    FileOwner, MEBIBYTE, Measured, MediaType, StoredFile, estimate, storage_full,
};
use crate::domains::persona::{Persona, PersonaKind};
use crate::domains::provider::Model;
use crate::domains::schedule::{Review, Schedule, ScheduleQuery};
use crate::shared::actor::Actor;
use crate::shared::constants::{MAX_PARALLEL_READS, REVIEW_CHATS_MAX};
use crate::shared::errors::DomainResult;
use crate::shared::ids::{ChatId, ModelId, PersonaId, ScheduleId};

/// The name of the file.
const FILE_NAME: &str = "chats.md";
/// Bytes of text that count as one token, as in `estimate`.
const BYTES_PER_TOKEN: usize = 4;
/// Runs looked at to find the last one that wrote a report.
const RUNS_LOOKED_AT: u32 = 10;
/// The part of the budget that instructions of personas may take, and the part of a chat's share
/// that one message may take, as one in so many.
const PART: usize = 4;
/// Ends a text that was cut.
const CUT: &str = " [cut]";

impl ChatService {
    /// Stores what `review` reads in `chat`, the new chat of its run by `model`.
    pub(super) async fn review_file(
        &self,
        actor: &Actor,
        review: &Review,
        schedule: &Schedule,
        chat: ChatId,
        model: &Model,
    ) -> DomainResult<StoredFile> {
        let content = self.review_text(actor, review, schedule, model).await?;
        let bytes = Bytes::from(content);
        let media_type = MediaType::Markdown;
        let size_bytes = bytes.len() as u64;
        let measured = Measured {
            media_type,
            size_bytes,
            sha256: Sha256::digest(&bytes).into(),
            token_estimate: estimate(media_type, size_bytes, None, None),
            page_count: None,
        };
        let owner = FileOwner::Chat(chat);
        let now = self.clock.now();
        let file = StoredFile::create(actor.user_id, owner, FILE_NAME, measured, now)?;
        let quota = self.max_storage_mb * MEBIBYTE;
        if self.stores.files.create(&file, bytes, quota).await? {
            Ok(file)
        } else {
            Err(storage_full(self.max_storage_mb))
        }
    }

    async fn review_text(
        &self,
        actor: &Actor,
        review: &Review,
        schedule: &Schedule,
        model: &Model,
    ) -> DomainResult<String> {
        let user = actor.user_id;
        let chats = self.reviewed_chats(actor, review, schedule.id()).await?;
        let histories: Vec<(Chat, Vec<Message>)> = stream::iter(chats)
            .map(|chat| async {
                let history = self.stores.messages.history(user, chat.id()).await?;
                DomainResult::Ok((chat, history))
            })
            .buffered(MAX_PARALLEL_READS)
            .try_collect()
            .await?;
        let mut seen = HashSet::new();
        let ids: Vec<PersonaId> = histories
            .iter()
            .map(|(chat, _)| chat.persona_id())
            .filter(|id| seen.insert(*id))
            .collect();
        let personas: Vec<Option<Persona>> = stream::iter(ids)
            .map(|id| self.stores.personas.get(user, id))
            .buffered(MAX_PARALLEL_READS)
            .try_collect()
            .await?;
        let personas: Vec<Persona> = personas.into_iter().flatten().collect();
        let models = self.stores.models.list(user).await?;
        let models = models
            .iter()
            .map(|model| (model.id(), model.display_name()))
            .collect();
        // Room stays for the prompt and the report.
        let tokens = match model.context_window() {
            Some(window) => review.tokens.min(window / 2),
            None => review.tokens,
        };
        let budget = usize::try_from(tokens)
            .unwrap_or(usize::MAX)
            .saturating_mul(BYTES_PER_TOKEN);
        Ok(transcript(&histories, &personas, &models, budget))
    }

    /// The picked chats and those of the picked personas that were used since the last report,
    /// the ones used last first. Reports are never reviewed themselves.
    async fn reviewed_chats(
        &self,
        actor: &Actor,
        review: &Review,
        schedule: ScheduleId,
    ) -> DomainResult<Vec<Chat>> {
        let user = actor.user_id;
        let since = self.last_report(actor, schedule).await?;
        let reviews: HashSet<ScheduleId> = self
            .stores
            .schedules
            .list(user, ScheduleQuery::default())
            .await?
            .iter()
            .filter(|schedule| schedule.review().is_some())
            .map(Schedule::id)
            .collect();
        let picked: Vec<Option<Chat>> = stream::iter(review.chats.clone())
            .map(|id| self.stores.chats.get(user, id))
            .buffered(MAX_PARALLEL_READS)
            .try_collect()
            .await?;
        let pages: Vec<_> = stream::iter(review.personas.clone())
            .map(|persona| {
                let query = ChatQuery {
                    persona: Some(persona),
                    limit: u32::try_from(REVIEW_CHATS_MAX).unwrap_or(u32::MAX),
                    ..ChatQuery::default()
                };
                self.stores.chats.list(user, query)
            })
            .buffered(MAX_PARALLEL_READS)
            .try_collect()
            .await?;
        let in_personas = pages
            .into_iter()
            .flat_map(|page| page.items)
            .map(|summary| summary.chat);
        let mut seen = HashSet::new();
        let mut chats: Vec<Chat> = picked
            .into_iter()
            .flatten()
            .chain(in_personas)
            .filter(|chat| since.is_none_or(|since| chat.updated_at() > since))
            .filter(|chat| chat.schedule_id().is_none_or(|id| !reviews.contains(&id)))
            .filter(|chat| seen.insert(chat.id()))
            .collect();
        chats.sort_by_key(|chat| std::cmp::Reverse(chat.updated_at()));
        chats.truncate(REVIEW_CHATS_MAX);
        Ok(chats)
    }

    /// When the last run started that answered. Chats of a failed one are read again.
    async fn last_report(
        &self,
        actor: &Actor,
        schedule: ScheduleId,
    ) -> DomainResult<Option<DateTime<Utc>>> {
        let query = ChatQuery {
            schedule: Some(schedule),
            limit: RUNS_LOOKED_AT,
            ..ChatQuery::default()
        };
        let mut runs = self.stores.chats.list(actor.user_id, query).await?.items;
        runs.sort_by_key(|run| std::cmp::Reverse(run.chat.created_at()));
        for run in runs {
            let chat = run.chat;
            let history = self.stores.messages.history(actor.user_id, chat.id());
            let answered = history.await?.iter().any(|message| {
                message.role() == Role::Assistant && message.status() == MessageStatus::Complete
            });
            if answered {
                return Ok(Some(chat.created_at()));
            }
        }
        Ok(None)
    }
}

/// The chats as Markdown, in at most `budget` bytes. What a short chat leaves goes to the ones
/// after it.
fn transcript(
    chats: &[(Chat, Vec<Message>)],
    personas: &[Persona],
    models: &HashMap<ModelId, &str>,
    budget: usize,
) -> String {
    if chats.is_empty() {
        return "No picked chat was used since the last report.\n".to_owned();
    }
    let mut text = String::new();
    let share = budget / PART / personas.len().max(1);
    for persona in personas {
        let mut section = format!("# {} {}\n\n", kind(persona), persona.name());
        section.push_str(match persona.instructions() {
            "" => "No instructions.",
            instructions => instructions,
        });
        text.push_str(&cut(section, share.saturating_sub(2)));
        text.push_str("\n\n");
    }
    for (index, (chat, history)) in chats.iter().enumerate() {
        let persona = personas
            .iter()
            .find(|persona| persona.id() == chat.persona_id());
        let share = budget.saturating_sub(text.len()) / (chats.len() - index);
        text.push_str(&chat_section(chat, persona, history, models, share));
    }
    text
}

fn kind(persona: &Persona) -> &'static str {
    match persona.role().kind {
        PersonaKind::Assistant => "Assistant",
        PersonaKind::Agent => "Agent",
    }
}

/// One chat in at most `share` bytes, without its earliest messages when it is longer.
fn chat_section(
    chat: &Chat,
    persona: Option<&Persona>,
    history: &[Message],
    models: &HashMap<ModelId, &str>,
    share: usize,
) -> String {
    const LEFT_OUT: &str = "(Earlier messages left out.)\n\n";
    let mut head = match chat.title() {
        "" => "# Chat without a title\n\n".to_owned(),
        title => format!("# Chat {title}\n\n"),
    };
    if let Some(persona) = persona {
        let _ = writeln!(head, "With {} {}.\n", persona.role().kind, persona.name());
    }
    if !chat.instructions().is_empty() {
        let instructions = cut(chat.instructions().to_owned(), share / PART);
        let _ = writeln!(head, "Instructions: {instructions}\n");
    }
    let head = cut(head, share);
    let mut room = share.saturating_sub(head.len() + LEFT_OUT.len());
    let mut kept = Vec::new();
    let mut whole = true;
    for message in history.iter().rev() {
        let Some(mut line) = message_section(message, models) else {
            continue;
        };
        line = cut(line, share / PART);
        line.push_str("\n\n");
        if line.len() > room {
            whole = false;
            break;
        }
        room -= line.len();
        kept.push(line);
    }
    let mut text = head;
    if !whole && share > text.len() + LEFT_OUT.len() {
        text.push_str(LEFT_OUT);
    }
    text.extend(kept.into_iter().rev());
    text
}

/// A message with how it went. Tools show by name and outcome, never with what they were given
/// or returned.
fn message_section(message: &Message, models: &HashMap<ModelId, &str>) -> Option<String> {
    let text = message.text_content();
    match message.role() {
        Role::User => {
            let speaker = match message.as_report() {
                Some(_) => "Schedule",
                None => "User",
            };
            let mut section = format!("## {speaker}\n\n{text}");
            for part in message.parts() {
                if let Part::File { name, .. } = part {
                    let _ = write!(section, "\nAttached: {name}");
                }
            }
            Some(section)
        }
        Role::Assistant => {
            let mut facts = Vec::new();
            if let Some(name) = message.model_id().and_then(|id| models.get(&id)) {
                facts.push((*name).to_owned());
            }
            if let Some(ms) = message.details().and_then(|details| details.total_ms) {
                facts.push(format!("{:.1} s", f64::from(ms) / 1_000.0));
            }
            if let Some(usage) = message.usage() {
                let count = |tokens: Option<u32>, kind: &str| {
                    tokens.map(|tokens| format!("{tokens} tokens {kind}"))
                };
                facts.extend(count(usage.input_tokens, "in"));
                facts.extend(count(usage.output_tokens, "out"));
            }
            if message.status() != MessageStatus::Complete {
                facts.push(message.status().as_str().replace('_', " "));
            }
            facts.extend(message.error().map(ToOwned::to_owned));
            let mut section = format!("## Assistant ({})\n\n{text}", facts.join(", "));
            for call in message.calls() {
                let _ = write!(section, "\nUsed the tool {}", call.tool_name);
            }
            Some(section)
        }
        Role::Tool => {
            let failed: Vec<&str> = message
                .parts()
                .iter()
                .filter_map(|part| match part {
                    Part::ToolResult(result) if result.status != ToolStatus::Ok => {
                        Some(result.status.as_str())
                    }
                    _ => None,
                })
                .collect();
            (!failed.is_empty()).then(|| format!("## Tools that failed: {}", failed.join(", ")))
        }
    }
}

/// `text` in at most `max` bytes.
fn cut(mut text: String, max: usize) -> String {
    if text.len() <= max {
        return text;
    }
    text.truncate(text.floor_char_boundary(max.saturating_sub(CUT.len())));
    if max >= CUT.len() {
        text.push_str(CUT);
    }
    text
}

#[cfg(test)]
mod tests {
    use chrono::Duration;

    use super::*;
    use crate::domains::chat::service::NewChat;
    use crate::domains::chat::service::fixture::{Fixture, fixture, model, send, server};
    use crate::domains::chat::turn::{PreparedTurn, ScheduledTurn};
    use crate::domains::file::FileRepository;
    use crate::domains::persona::NewPersona;
    use crate::domains::schedule::NewSchedule;
    use crate::ports::clock::Clock;
    use crate::shared::errors::DomainError;
    use crate::testing::actor;

    async fn ask(f: &Fixture, caller: &Actor, persona: Option<PersonaId>, text: &str) -> ChatId {
        let input = NewChat {
            persona_id: persona,
            model_id: Some(model(f, caller).await),
            ..NewChat::default()
        };
        let chat = f.chats.create(caller, input).await.unwrap();
        let sent = f.chats.prepare(caller, chat.id(), send(text)).await;
        sent.unwrap();
        chat.id()
    }

    async fn review(f: &Fixture, caller: &Actor, review: Review) -> ScheduleId {
        let input = NewSchedule {
            name: "Review".to_owned(),
            cron: "0 9 * * 1".to_owned(),
            timezone: "UTC".to_owned(),
            model_id: Some(model(f, caller).await),
            review: Some(review),
            ..NewSchedule::default()
        };
        f.schedules.create(caller, input).await.unwrap().id()
    }

    /// Starts a run and gives its turn with the text of its file.
    async fn run(f: &Fixture, caller: &Actor, schedule: ScheduleId) -> (PreparedTurn, String) {
        let firing = f.schedules.run_now(caller, schedule).await.unwrap();
        let turn = match f.chats.prepare_scheduled(firing).await.unwrap() {
            ScheduledTurn::Ready(turn) => *turn,
            paused @ ScheduledTurn::Paused { .. } => panic!("{paused:?}"),
        };
        let file = turn.history[0]
            .files()
            .next()
            .expect("the chats are attached");
        let bytes = f
            .store
            .content(caller.user_id, file)
            .await
            .unwrap()
            .unwrap();
        (turn, String::from_utf8(bytes.to_vec()).unwrap())
    }

    #[tokio::test]
    async fn a_review_reads_the_picked_chats_only_and_gets_no_tools() {
        let f = fixture();
        let (caller, stranger) = (actor(), actor());
        let input = NewPersona {
            name: "Garden".to_owned(),
            instructions: "Answer like a gardener.".to_owned(),
            tool_server_ids: vec![server(&f, &caller).await],
            ..NewPersona::default()
        };
        let persona = f.personas.create(&caller, input).await.unwrap().id();
        ask(&f, &caller, Some(persona), "When do I plant garlic?").await;
        let picked = ask(&f, &caller, None, "Plan my week.").await;
        ask(&f, &caller, None, "A secret nobody picked.").await;
        let foreign = ask(&f, &stranger, None, "A stranger's words.").await;

        let picks = Review {
            personas: vec![persona],
            chats: vec![picked, foreign],
            tokens: 20_000,
        };
        let id = review(&f, &caller, picks).await;
        let (turn, text) = run(&f, &caller, id).await;
        for part in ["garlic", "Answer like a gardener.", "Plan my week."] {
            assert!(text.contains(part), "{part} in {text}");
        }
        for part in ["secret", "stranger"] {
            assert!(!text.contains(part), "{part} in {text}");
        }
        assert!(turn.context.tools.is_empty(), "nothing to change with");

        let chat = turn.chat.id();
        let next = f.chats.prepare(&caller, chat, send("Tell me more.")).await;
        assert!(next.unwrap().context.tools.is_empty(), "also not later");
    }

    #[tokio::test]
    async fn the_next_review_reads_what_was_used_since_the_last_report() {
        let f = fixture();
        let caller = actor();
        let first = ask(&f, &caller, None, "An older question.").await;
        let second = ask(&f, &caller, None, "Another question.").await;
        let picks = Review {
            personas: Vec::new(),
            chats: vec![first, second],
            tokens: 20_000,
        };
        let id = review(&f, &caller, picks).await;
        f.clock.advance(Duration::hours(1));
        let (turn, _) = run(&f, &caller, id).await;

        f.clock.advance(Duration::hours(1));
        let (_, text) = run(&f, &caller, id).await;
        assert!(text.contains("An older question."), "no report was written");

        let report = Message::assistant(
            caller.user_id,
            turn.chat.id(),
            turn.model.id(),
            turn.provider.id(),
            f.clock.now(),
        );
        let mut parts = report.to_parts();
        parts.status = MessageStatus::Complete;
        let report = Message::restore(parts);
        let messages = &f.chats.stores.messages;
        messages.append(caller.user_id, &report).await.unwrap();
        f.clock.advance(Duration::hours(1));
        let more = f.chats.prepare(&caller, second, send("And now?")).await;
        more.unwrap();
        let (_, text) = run(&f, &caller, id).await;
        assert!(text.contains("And now?"), "{text}");
        assert!(!text.contains("An older question."), "{text}");
    }

    #[tokio::test]
    async fn a_review_that_does_not_fit_the_storage_leaves_no_chat() {
        let f = fixture();
        let caller = actor();
        let chats = vec![ask(&f, &caller, None, "Hello.").await];
        let picks = Review {
            personas: Vec::new(),
            chats,
            tokens: 20_000,
        };
        let id = review(&f, &caller, picks).await;
        let mut full = f.chats.clone();
        full.max_storage_mb = 0;
        let firing = f.schedules.run_now(&caller, id).await.unwrap();
        let failed = full.prepare_scheduled(firing).await;
        assert!(matches!(failed, Err(DomainError::BusinessRule { .. })));
        let chats = f.chats.list(&caller, ChatQuery::default()).await.unwrap();
        assert_eq!(chats.items.len(), 1);
    }

    #[test]
    fn the_budget_holds_and_the_newest_messages_stay() {
        let user = actor().user_id;
        let now = Utc::now();
        let chats: Vec<(Chat, Vec<Message>)> = (0..3)
            .map(|chat| {
                let chat = Chat::create(user, PersonaId::first(user), now)
                    .titled_by(&format!("Chat {chat}"));
                let history = (0..200)
                    .map(|number| {
                        let text = format!("message {number} äöü {}", "x".repeat(40));
                        Message::user(user, chat.id(), vec![Part::Text { text }], now)
                    })
                    .collect();
                (chat, history)
            })
            .collect();
        for budget in [0, 100, 4_000, 20_000] {
            let text = transcript(&chats, &[], &HashMap::new(), budget);
            assert!(text.len() <= budget, "{} for {budget}", text.len());
        }
        let text = transcript(&chats, &[], &HashMap::new(), 4_000);
        assert_eq!(text.matches("message 199 ").count(), 3, "{text}");
        assert!(!text.contains("message 0 "));
        assert!(text.contains("Earlier messages left out."));
    }
}
