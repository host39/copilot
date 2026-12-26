//! The search of documents end to end, on a small set of questions: by word alone against words
//! and meaning together. CI runs it with an embedding model that knows a few words
//! ([`WordEmbedder`]). To measure a real one, set `EMBEDDING_URL` (an OpenAI-compatible base
//! URL), `EMBEDDING_MODEL`, and its `EMBEDDING_QUERY_PREFIX` and `EMBEDDING_DOCUMENT_PREFIX`,
//! and add `--nocapture`.

use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use axum::http::{Method, StatusCode};
use copilot_core::testing::WordEmbedder;
use copilot_core::{
    Actor, Chat, ChatId, ChatRepository, EmbeddingModel, Extension, ExtensionTurn, NewEmbedding,
    RunMode, Switches, SystemClock, UserId, UserSettings,
};
use copilot_database::{DbPool, PgStore};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::App;
use crate::config::AppConfig;
use crate::helpers::bootstrap;
use crate::helpers::services::Adapters;
use crate::helpers::testing::{
    config_with, live_with, mock, multipart, other_user, register, request, send,
};

const FILES: [(&str, &str); 12] = [
    (
        "boiler.txt",
        "The boiler shuts down when the water passes 80 degrees. Let it cool for an hour and \
         press the reset button.",
    ),
    (
        "lease.txt",
        "The tenant transfers the monthly rent by the third working day. After ten days a late \
         fee of 25 euros applies.",
    ),
    (
        "bread.txt",
        "Mix flour, water and yeast, let the dough rest overnight and bake it for forty minutes.",
    ),
    (
        "bike.txt",
        "Turn the barrel adjuster until the chain moves to the next gear without noise.",
    ),
    (
        "router.txt",
        "Hold the small button on the back for ten seconds to restore the factory settings. The \
         password is printed on the label.",
    ),
    (
        "insurance.txt",
        "Water damage by a burst pipe is covered up to 10,000 euros. Report it within 48 hours.",
    ),
    (
        "cat.txt",
        "Give the cat one tablet with food in the morning for five days. Call the vet if she \
         vomits.",
    ),
    (
        "garden.txt",
        "Cut the roses back in February, before new shoots appear, and feed them in April.",
    ),
    (
        "car.txt",
        "Replace the engine oil every 15,000 km or once a year. The filter is changed at the \
         same time.",
    ),
    (
        "travel.txt",
        "The night train leaves Vienna at 21:40 and reaches Venice at 8:24. Seats must be \
         reserved.",
    ),
    (
        "pension.txt",
        "You may retire at 67. Each year earlier lowers the monthly payment by 3.6 percent.",
    ),
    (
        "washing.txt",
        "Wool goes in at 30 degrees with a slow spin. Dry it flat, away from the heater.",
    ),
];

/// These share a telling word with their file.
const BY_WORD: [(&str, &str); 6] = [
    ("When is the monthly rent due?", "lease.txt"),
    ("How often do I replace the engine oil?", "car.txt"),
    ("Which button restores the factory settings?", "router.txt"),
    ("Does the insurance pay for a burst pipe?", "insurance.txt"),
    ("When do I cut the roses?", "garden.txt"),
    ("How do I dry wool?", "washing.txt"),
];

/// These share none, only words like "the".
const BY_MEANING: [(&str, &str); 8] = [
    ("What happens if my heating gets too hot?", "boiler.txt"),
    (
        "Is there a penalty for overdue payments to my landlord?",
        "lease.txt",
    ),
    ("How do I make a loaf?", "bread.txt"),
    ("Shifting is loud on my bicycle", "bike.txt"),
    ("I forgot the wifi code", "router.txt"),
    ("My pet is ill, how many pills does it get?", "cat.txt"),
    ("How do I get from Austria to Italy by rail?", "travel.txt"),
    ("What do I lose when I stop my career early?", "pension.txt"),
];

struct Fixture {
    app: App,
    db: DbPool,
    admin: String,
    user: Actor,
    token: String,
    chat: Chat,
}

/// A config with the embedding model of the environment, or one that [`WordEmbedder`] answers.
fn setup() -> (AppConfig, Adapters, bool) {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let url = var("EMBEDDING_URL");
    let live = !url.is_empty();
    let connection = mock(if live { &url } else { "http://127.0.0.1:1/v1" });
    let mut config = config_with(vec![connection]);
    config.features.rag = true;
    let input = NewEmbedding {
        model: format!(
            "mock/{}",
            if live {
                var("EMBEDDING_MODEL")
            } else {
                "words".to_owned()
            }
        ),
        dimensions: Some(768),
        query_prefix: var("EMBEDDING_QUERY_PREFIX"),
        document_prefix: var("EMBEDDING_DOCUMENT_PREFIX"),
        price: 0.0,
    };
    let model = EmbeddingModel::define(input, &config.providers.connections);
    config.providers.embedding = Some(model.expect("a model"));
    let mut adapters =
        Adapters::create(&bootstrap::setup(&config)).expect("the outbound clients build");
    if !live {
        adapters.embedder = Arc::new(WordEmbedder::default());
    }
    (config, adapters, live)
}

async fn fixture(db: DbPool, config: AppConfig, adapters: Adapters) -> Fixture {
    let store = PgStore::new(db.clone(), Arc::new(SystemClock), config.identity.cipher());
    let app = live_with(db.clone(), config, adapters).await;
    let admin = register(&app.router, "admin").await;
    let token = other_user(&app.router, &admin, "reader").await;
    let me = send(
        app.router.clone(),
        request(Method::GET, "/api/auth/me", Some(&token), None),
    )
    .await;
    let id = me.body["data"]["id"].as_str().expect("the user").parse();
    let user = Actor::new(UserId::new(id.expect("an id")), false);
    let chat = send(
        app.router.clone(),
        request(Method::POST, "/api/chats", Some(&token), Some(json!({}))),
    )
    .await;
    let id = chat.body["data"]["id"].as_str().expect("a chat").parse();
    let chat = store
        .get(user.user_id, ChatId::new(id.expect("an id")))
        .await;
    let chat = chat.expect("read").expect("the chat");
    Fixture {
        app,
        db,
        admin,
        user,
        token,
        chat,
    }
}

impl Fixture {
    async fn call(&self, method: Method, uri: &str, token: &str, body: Option<Value>) -> Value {
        let request = request(method, uri, Some(token), body);
        let mut response = send(self.app.router.clone(), request).await;
        assert!(response.status.is_success(), "{uri}: {}", response.body);
        response.body["data"].take()
    }

    async fn upload(&self, name: &str, text: &str) -> String {
        let uri = format!("/api/chats/{}/files", self.chat.id());
        let request = multipart(&uri, &self.token, &[("file", name, text.as_bytes())]);
        let response = send(self.app.router.clone(), request).await;
        assert_eq!(response.status, StatusCode::CREATED, "{}", response.body);
        response.body["data"]["id"]
            .as_str()
            .expect("an id")
            .to_owned()
    }

    /// The files of the passages a model gets for `query`, best first.
    async fn found(&self, query: &str, documents: bool) -> Vec<String> {
        let switches = Switches {
            search: true,
            documents,
            ..Switches::default()
        };
        let now = self.chat.created_at();
        let settings = UserSettings::empty(self.user.user_id, now).with_switches(switches, now);
        let turn = ExtensionTurn {
            actor: &self.user,
            chat: &self.chat,
            settings: &settings,
            tools: true,
            mode: RunMode::Interactive,
            runs: None,
        };
        let retrieval = self.app.state.retrieval.as_ref().expect("search is on");
        let arguments = json!({ "query": query });
        let answer = retrieval.call(&turn, "search_files", &arguments);
        let answer = answer.await.expect("its tool").expect("an answer");
        let passages = answer["passages"].as_array().expect("passages");
        let names = passages.iter().map(|passage| passage["file"].as_str());
        names.map(|name| name.expect("a name").to_owned()).collect()
    }

    /// How well the questions find their file: the mean of 1/place, and how many have it first.
    async fn score(&self, questions: &[(&str, &str)], documents: bool) -> (f64, usize) {
        let (mut sum, mut first) = (0.0, 0);
        for (question, file) in questions {
            let found = self.found(question, documents).await;
            let place = found.iter().position(|name| name == file);
            if place == Some(0) {
                first += 1;
            }
            sum += place.map_or(0.0, |place| 1.0 / (place + 1) as f64);
        }
        (sum / questions.len() as f64, first)
    }

    async fn vectors(&self) -> i64 {
        let count = sqlx::query_scalar("SELECT count(*) FROM vectors.chunks");
        count.fetch_one(&self.db).await.expect("counted")
    }
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn meaning_finds_what_words_miss(db: DbPool) {
    let (config, adapters, live) = setup();
    let f = fixture(db, config, adapters).await;
    let shutdown = CancellationToken::new();
    let documents = f.app.state.documents.clone().expect("documents are on");
    let task = documents.start(shutdown.clone());
    let on = json!({ "documents": true, "search": true });
    f.call(Method::PATCH, "/api/settings", &f.token, Some(on))
        .await;
    let service = f
        .call(Method::GET, "/api/capabilities", &f.token, None)
        .await;
    assert_eq!(service["embeddingService"], "Mock");
    let refused = request(Method::GET, "/api/embedding", Some(&f.token), None);
    let refused = send(f.app.router.clone(), refused).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let status = f.call(Method::GET, "/api/embedding", &f.admin, None).await;
    assert_eq!(
        status["confirmed"], true,
        "there was nothing to catch up on"
    );

    let mut ids = Vec::new();
    for (name, text) in FILES {
        ids.push(f.upload(name, text).await);
    }
    for turn in 0.. {
        let status = f.call(Method::GET, "/api/embedding", &f.admin, None).await;
        assert_eq!(status["error"], Value::Null);
        if status["files"] == 0 {
            break;
        }
        assert!(turn < 600, "{status}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(f.vectors().await, 12);

    for (kind, questions) in [("word", &BY_WORD[..]), ("meaning", &BY_MEANING[..])] {
        let (words, words_first) = f.score(questions, false).await;
        let (both, both_first) = f.score(questions, true).await;
        let all = questions.len();
        let line = format!(
            "questions by {kind}: words {words:.2} ({words_first} of {all} first), \
             words and meaning {both:.2} ({both_first} of {all} first)"
        );
        writeln!(std::io::stdout(), "{line}").expect("written");
        assert!(both >= words, "{line}");
        assert!(live || both > 0.9, "{line}");
    }

    let uri = format!("/api/files/{}", ids[0]);
    f.call(Method::DELETE, &uri, &f.token, None).await;
    assert_eq!(f.vectors().await, 11);
    shutdown.cancel();
    task.await.expect("the loop ends");
}
