//! End-to-end encryption of the signed-in person's account on this device.

mod client;
mod ring;
mod sync;
mod ways;

use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderValue, Request, Response};
use copilot_contracts::{
    AppEncryption, AppEncryptionState, EncryptionPhase, NewKeyRequest, UnlockRequest, UnlockWay,
};
use copilot_core::{Clock, DocumentReader, DomainError, UserId};
use rsauth::base64url;
use rsauth::vault::{
    Envelope, Keys, OsRandom, RecoveryKey, SlotKind, Standing, VaultError, new_id, standing,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::{Mutex, Notify, RwLock};
use tokio::task::AbortHandle;
use url::Url;
use uuid::Uuid;

use crate::encryption::client::Client;
use crate::encryption::ring::Ring;
use crate::encryption::sync::{Outcome, Sync, Upstream, View, blocking};
use crate::encryption::ways::{make_slot, new_keys, slot_kind, unlock_with};
use crate::error::{Answer, DeviceError};
use crate::local::Local;
use crate::profile::JsonFile;
use crate::remote::Remote;
use crate::secrets::SecretStore;
use crate::store::{Store, StoreKey, Task};

/// The note with the answer to who is signed in.
const PERSON: &str = "person";

pub struct Encryption {
    remote: Arc<Remote>,
    secrets: Arc<dyn SecretStore>,
    reader: Arc<dyn DocumentReader>,
    folder: PathBuf,
    clock: Arc<dyn Clock>,
    /// One change of the state at a time.
    turn: Mutex<()>,
    account: RwLock<Option<Arc<Account>>>,
}

/// The account of the person whose session the window uses.
struct Account {
    user: UserId,
    client: Client,
    state: RwLock<State>,
}

#[derive(Clone)]
enum State {
    /// Nobody could ask the server yet.
    Unknown,
    Off,
    Locked,
    Unproven,
    Open(Arc<Open>),
}

/// An unlocked account.
struct Open {
    sync: Sync,
    local: Arc<Local>,
    remembered: bool,
    task: AbortHandle,
}

impl Drop for Open {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// What a device remembers of an account besides its key.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Memory {
    /// The highest epoch of the vault that a key confirmed. A server that shows an older one is
    /// not believed.
    seen: i64,
    /// Encryption was turned off with the key, so that no vault is an answer to believe.
    is_off: bool,
    /// The key was made here, and the server has not said yet that it knows it.
    is_new: bool,
    /// The key of the database, sealed with the key of the account.
    store: Option<Envelope>,
}

/// Which account the last session belonged to, for a start without the server.
#[derive(Deserialize, Serialize)]
struct Remembered {
    keys: String,
    session: String,
}

impl Encryption {
    pub fn new(
        remote: Arc<Remote>,
        secrets: Arc<dyn SecretStore>,
        reader: Arc<dyn DocumentReader>,
        folder: PathBuf,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            remote,
            secrets,
            reader,
            folder,
            clock,
            turn: Mutex::default(),
            account: RwLock::default(),
        }
    }

    fn memory(&self, user: UserId) -> JsonFile<Memory> {
        JsonFile::new(self.folder.join(format!("{user}.json")))
    }

    fn database(&self, user: UserId) -> PathBuf {
        self.folder.join(format!("{user}.db"))
    }

    fn remembered(&self, user: UserId) -> Option<Remembered> {
        let value = self.secrets.read(&user.to_string())?;
        serde_json::from_str(&value).ok()
    }

    /// The account of the session, which may be a new one.
    async fn account(self: &Arc<Self>, server: &Url, token: &HeaderValue) -> Answer<Arc<Account>> {
        let known = |account: &Option<Arc<Account>>| {
            let account = account.as_ref()?;
            let is_same = account.client.server == *server && account.client.token() == *token;
            is_same.then(|| Arc::clone(account))
        };
        if let Some(account) = known(&*self.account.read().await) {
            return Ok(account);
        }
        let _turn = self.turn.lock().await;
        if let Some(account) = known(&*self.account.read().await) {
            return Ok(account);
        }
        let client = Client::new(Arc::clone(&self.remote), server.clone(), token.clone());
        let last: JsonFile<Uuid> = JsonFile::new(self.folder.join("last.json"));
        // The person whose encrypted account this session opened before.
        let known = last.read().ok().filter(|user| {
            let remembered = self.remembered(UserId::new(*user));
            remembered.is_some_and(|it| Some(it.session.as_str()) == token.to_str().ok())
        });
        let user = match (client.who().await, known) {
            // As somebody else, the person would write to an account that is not encrypted.
            (Ok(user), Some(known)) if user != known => {
                return Err(DomainError::business_rule(
                    "The server says that this session belongs to somebody else. Nothing was sent.",
                    "SESSION_OF_ANOTHER",
                )
                .into());
            }
            (Ok(user), _) => user,
            // Without the server, the last person goes on where they were.
            (Err(DeviceError::Unreachable(_)), Some(known)) => known,
            (Err(error), _) => return Err(error),
        };
        let user = UserId::new(user);
        last.write(&user.uuid()).map_err(folder_failed)?;
        let mut current = self.account.write().await;
        if let Some(account) = current.as_ref().filter(|account| account.user == user) {
            // The same person signed in again.
            account.client.set_token(token.clone());
            if let State::Open(open) = &*account.state.read().await {
                self.remember(user, &open.sync.ring.current, token);
                open.sync.kick.notify_one();
            }
            return Ok(Arc::clone(account));
        }
        let account = Arc::new(Account {
            user,
            client,
            state: RwLock::new(State::Unknown),
        });
        let before = current.replace(Arc::clone(&account));
        drop(current);
        if let Some(before) = before {
            self.set_state(&before, State::Unknown).await;
        }
        if let Err(error) = self.look(&account).await {
            tracing::warn!(error = %error, "device.encryption.look.failed");
        }
        Ok(account)
    }

    fn remember(&self, user: UserId, keys: &Keys, token: &HeaderValue) -> bool {
        let remembered = Remembered {
            keys: keys.export().to_string(),
            session: token.to_str().unwrap_or_default().to_owned(),
        };
        let value = serde_json::to_string(&remembered);
        value.is_ok_and(|value| self.secrets.write(&user.to_string(), &value))
    }

    /// The key that this device holds.
    async fn held(&self, account: &Account) -> Option<Keys> {
        if let State::Open(open) = &*account.state.read().await {
            return Some(open.sync.ring.current.clone());
        }
        let remembered = self.remembered(account.user)?;
        Keys::import(&remembered.keys).ok()
    }

    /// Whether the person is turning encryption off on this device. Only an open account counts: an
    /// end that shows up at a start needs the person's word.
    async fn is_turning_off(&self, account: &Account) -> Answer<bool> {
        let State::Open(open) = account.state.read().await.clone() else {
            return Ok(false);
        };
        Ok(open.sync.store.task().await? == Some(Task::TurnOff))
    }

    /// Reads the vault and decides what the device may do. The caller has the turn.
    async fn look(self: &Arc<Self>, account: &Arc<Account>) -> Answer<()> {
        let mut held = self.held(account).await;
        let is_turning_off = self.is_turning_off(account).await?;
        let mut memory = self.memory(account.user).read().map_err(folder_failed)?;
        let read = async {
            let vault = account.client.vault().await?;
            let retired = account.client.retired().await?;
            Ok((vault, retired))
        };
        let (vault, retired) = match read.await {
            Ok(read) => read,
            Err(error @ DeviceError::Unreachable(_)) => {
                // What is here already can be read without the server.
                let is_closed = !matches!(&*account.state.read().await, State::Open(_));
                if let Some(keys) = held.filter(|_| is_closed && memory.store.is_some()) {
                    return self.open(account, Ring::new(keys, &[]), memory).await;
                }
                return Err(error);
            }
            Err(error) => return Err(error),
        };
        let header = vault.as_ref().map(|vault| &vault.header);
        if memory.is_new && header.is_none() {
            // The server never got it.
            self.forget(account.user, memory.seen, true);
            held = None;
            memory = Memory {
                seen: memory.seen,
                is_off: true,
                ..Memory::default()
            };
        }
        let is_known = memory.is_off && held.is_none() && header.is_none();
        let seen = if is_known { 0 } else { memory.seen };
        match standing(held.as_ref(), seen, header, &retired, is_turning_off) {
            Ok(Standing::Off) => {
                self.set_state(account, State::Off).await;
                let kid = held.as_ref().map(|held| held.kid().to_string());
                let ended = retired
                    .iter()
                    .find(|retired| Some(&retired.kid) == kid.as_ref());
                let after = ended.map_or(0, |ended| ended.epoch + 1);
                self.forget(account.user, memory.seen.max(after), true);
            }
            Ok(Standing::Locked) => {
                if memory.is_off {
                    // Another device turned it on again.
                    memory.is_off = false;
                    self.memory(account.user)
                        .write(&memory)
                        .map_err(folder_failed)?;
                }
                self.set_state(account, State::Locked).await;
            }
            Ok(Standing::Unlocked) => {
                let (Some(keys), Some(header)) = (held, header) else {
                    return Ok(());
                };
                memory.seen = header.epoch;
                let ring = Ring::new(keys, &retired);
                self.open(account, ring, memory).await?;
            }
            // The server can show an end that it refused before, so only the person knows.
            Ok(Standing::Ended) | Err(VaultError::Unproven) => {
                self.set_state(account, State::Unproven).await
            }
            Err(error) => {
                self.set_state(account, State::Unknown).await;
                return Err(refused(&error).into());
            }
        }
        Ok(())
    }

    async fn set_state(&self, account: &Account, state: State) {
        *account.state.write().await = state;
    }

    fn delete_database(&self, user: UserId) {
        for file in Store::files(&self.database(user)) {
            if let Err(error) = std::fs::remove_file(file)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!(error = %error, "device.store.delete.failed");
            }
        }
    }

    /// Opens the database with `ring`, starts to sync it and answers the window from it.
    async fn open(
        self: &Arc<Self>,
        account: &Arc<Account>,
        ring: Ring,
        mut memory: Memory,
    ) -> Answer<()> {
        let user = account.user;
        // The tasks of the one before end first.
        self.set_state(account, State::Unknown).await;
        let known = memory.store.as_ref();
        let known = known.and_then(|sealed| ring.open_here::<String>(user.uuid(), sealed).ok());
        let known = known.and_then(|key| StoreKey::try_from(base64url::decode(&key)?).ok());
        let path = self.database(user);
        let task = {
            let (path, clock) = (path.clone(), Arc::clone(&self.clock));
            move || {
                Ok(known.and_then(|key| {
                    let store = Store::open(&path, &key, user, clock).inspect_err(|error| {
                        tracing::warn!(error = %error, "device.store.open.failed");
                    });
                    Some((key, store.ok()?))
                }))
            }
        };
        let opened = blocking(task).await?;
        let (key, store) = match opened {
            Some(opened) => opened,
            None => {
                // Everything comes from the server again.
                self.delete_database(user);
                let key = random_key();
                let store = Store::open(&path, &key, user, Arc::clone(&self.clock));
                let store = store.map_err(|error| error.domain("device.store.create.failed"))?;
                (key, store)
            }
        };
        if memory.is_new {
            store.set_task(Some(Task::Start)).await?;
        }
        (memory.is_new, memory.is_off) = (false, false);
        memory.store = Some(ring.seal_here(user.uuid(), &base64url::encode(&key))?);
        self.memory(user).write(&memory).map_err(folder_failed)?;
        let remembered = self.remember(user, &ring.current, &account.client.token());

        if store.is_resealed(&ring.kid()).await? {
            ring.retire();
        }
        store.set_server(Arc::new(Upstream {
            client: account.client.clone(),
            ring: ring.clone(),
        }));
        let reader = Arc::clone(&self.reader);
        let local = Local::open(user, store.clone(), Arc::clone(&self.clock), reader).await;
        let local = local.map_err(|error| DomainError::internal("device.open.failed", error))?;
        let local = Arc::new(local);
        let sync = Sync {
            client: account.client.clone(),
            ring,
            store,
            local: Arc::downgrade(&local),
            view: Arc::default(),
            kick: Arc::new(Notify::new()),
        };
        let task = tokio::spawn({
            // Weak, since the account holds this task.
            let (encryption, account) = (Arc::downgrade(self), Arc::downgrade(account));
            let sync = sync.clone();
            async move {
                let outcome = sync.run().await;
                // On its own, since the new state ends this task.
                let kept = (encryption.upgrade(), account.upgrade());
                if let (Some(encryption), Some(account)) = kept {
                    tokio::spawn(encryption.follow(account, outcome));
                }
            }
        });
        let open = Open {
            sync,
            local,
            remembered,
            task: task.abort_handle(),
        };
        self.set_state(account, State::Open(Arc::new(open))).await;
        Ok(())
    }

    /// Boxed, since looking may open the account, which follows it again.
    fn follow(
        self: Arc<Self>,
        account: Arc<Account>,
        outcome: Outcome,
    ) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(async move {
            let _turn = self.turn.lock().await;
            tracing::info!(?outcome, "device.encryption.changed");
            if let Outcome::Off(Some(epoch)) = outcome
                && let Err(error) = self.note_end(account.user, epoch)
            {
                tracing::warn!(error = %error, "device.memory.write.failed");
            }
            if let Err(error) = self.look(&account).await {
                tracing::warn!(error = %error, "device.encryption.look.failed");
                self.set_state(&account, State::Unknown).await;
            }
        })
    }

    /// The account of the session and where it stands, asked again when nobody knows or when
    /// another device may have turned encryption on.
    async fn current_state(
        self: &Arc<Self>,
        server: &Url,
        token: &HeaderValue,
        is_known_off: bool,
    ) -> Answer<(Arc<Account>, State)> {
        let account = self.account(server, token).await?;
        let is_open_question = |state: &State| match state {
            State::Unknown => true,
            State::Off => !is_known_off,
            _ => false,
        };
        if is_open_question(&*account.state.read().await) {
            let _turn = self.turn.lock().await;
            if is_open_question(&*account.state.read().await) {
                self.look(&account).await?;
            }
        }
        let state = account.state.read().await.clone();
        Ok((account, state))
    }

    /// Answers a request for the person's own data, or gives it back for the server.
    pub async fn handle(
        self: &Arc<Self>,
        server: &Url,
        request: Request<Bytes>,
    ) -> Answer<Result<Response<Body>, Request<Bytes>>> {
        let Some(token) = request.headers().get(AUTHORIZATION).cloned() else {
            return Ok(Err(request));
        };
        // When the server refuses the session, that is the answer. The request does not go there,
        // because it may hold what an encrypted account keeps from it.
        let (_, state) = self.current_state(server, &token, true).await?;
        match state {
            State::Off => Ok(Err(request)),
            State::Open(open) if open.sync.is_ready().await? => {
                Ok(Ok(open.local.handle(request).await))
            }
            _ => Err(DomainError::business_rule(
                "This account is encrypted. Unlock it first.",
                "ENCRYPTION_REQUIRED",
            )
            .into()),
        }
    }

    pub async fn status(
        self: &Arc<Self>,
        server: &Url,
        token: &HeaderValue,
    ) -> Answer<AppEncryption> {
        let (_, state) = self.current_state(server, token, false).await?;
        let mut status = AppEncryption {
            state: AppEncryptionState::Off,
            elsewhere: false,
            problem: None,
            unsent: 0,
            remembered: false,
            ways: Vec::new(),
        };
        match state {
            State::Unknown | State::Off => {}
            State::Unproven => status.state = AppEncryptionState::Unproven,
            State::Locked => status.state = AppEncryptionState::Locked,
            State::Open(open) => {
                let View {
                    phase,
                    elsewhere,
                    problem,
                } = open.sync.view();
                let task = open.sync.store.task().await?;
                let standing = open.sync.store.standing(&open.sync.ring.kid()).await?;
                status.state = match (phase, task) {
                    _ if open.sync.is_ready().await? => AppEncryptionState::On,
                    (Some(EncryptionPhase::Opening | EncryptionPhase::Opened), _)
                    | (_, Some(Task::TurnOff)) => AppEncryptionState::TurningOff,
                    (None, None) if elsewhere => AppEncryptionState::TurningOn,
                    (Some(EncryptionPhase::Sealed) | None, None) => AppEncryptionState::Loading,
                    _ => AppEncryptionState::TurningOn,
                };
                status.unsent = standing.waiting;
                status.remembered = open.remembered;
                (status.elsewhere, status.problem) = (elsewhere, problem);
            }
        }
        Ok(status)
    }

    /// The ways to unlock the account.
    pub async fn ways(
        self: &Arc<Self>,
        server: &Url,
        token: &HeaderValue,
    ) -> Answer<Vec<UnlockWay>> {
        let account = self.account(server, token).await?;
        let vault = account.client.vault().await?;
        Ok(vault.as_ref().map(ways::list).unwrap_or_default())
    }

    /// Makes a key and lets the sync turn encryption on with it.
    pub async fn turn_on(
        self: &Arc<Self>,
        server: &Url,
        token: &HeaderValue,
        input: NewKeyRequest,
    ) -> Answer<()> {
        let account = self.account(server, token).await?;
        let _turn = self.turn.lock().await;
        if !matches!(&*account.state.read().await, State::Off) {
            return Err(changed().into());
        }
        let mut memory = self.memory(account.user).read().map_err(folder_failed)?;
        account.client.check_seal().await?;
        let epoch = account.client.next_epoch().await?.max(memory.seen + 1);
        let (keys, slots) = new_keys(input).await?;
        let vault = keys.create(slots, epoch).map_err(|error| refused(&error))?;
        // Remembered first: the vault may exist although the answer gets lost.
        memory.is_new = true;
        self.memory(account.user)
            .write(&memory)
            .map_err(folder_failed)?;
        self.remember(account.user, &keys, &account.client.token());
        if let Err(error) = account.client.create(&vault).await {
            self.set_state(&account, State::Unknown).await;
            return Err(error);
        }
        memory.seen = epoch;
        self.open(&account, Ring::new(keys, &[]), memory).await
    }

    pub async fn turn_off(self: &Arc<Self>, server: &Url, token: &HeaderValue) -> Answer<()> {
        let (_, open) = self.opened(server, token).await?;
        let _turn = self.turn.lock().await;
        open.sync.store.set_task(Some(Task::TurnOff)).await?;
        // Nothing starts another one while there is a task.
        open.local.stop().await;
        open.sync.kick.notify_one();
        Ok(())
    }

    /// Goes on with what another device started, from here.
    pub async fn take_over(self: &Arc<Self>, server: &Url, token: &HeaderValue) -> Answer<()> {
        let (_, open) = self.opened(server, token).await?;
        let view = open.sync.view();
        let task = match view.phase {
            _ if !view.elsewhere => return Err(changed().into()),
            None | Some(EncryptionPhase::Sealing) => Task::Start,
            Some(EncryptionPhase::Opening | EncryptionPhase::Opened) => Task::TurnOff,
            Some(EncryptionPhase::Sealed) => return Err(changed().into()),
        };
        open.sync.store.set_task(Some(task)).await?;
        open.sync.kick.notify_one();
        Ok(())
    }

    /// Keeps the account encrypted after all.
    pub async fn stay_on(self: &Arc<Self>, server: &Url, token: &HeaderValue) -> Answer<()> {
        let (account, open) = self.opened(server, token).await?;
        open.sync.store.set_task(None).await?;
        if open.sync.view().phase == Some(EncryptionPhase::Opening) {
            account.client.cancel_open().await?;
        }
        open.sync.kick.notify_one();
        Ok(())
    }

    pub async fn unlock(
        self: &Arc<Self>,
        server: &Url,
        token: &HeaderValue,
        input: UnlockRequest,
    ) -> Answer<()> {
        let account = self.account(server, token).await?;
        let _turn = self.turn.lock().await;
        let vault = account.client.vault().await?.ok_or_else(changed)?;
        let retired = account.client.retired().await?;
        let mut memory = self.memory(account.user).read().map_err(folder_failed)?;
        let (header, seen) = (vault.header, memory.seen);
        let task = move || unlock_with(&header, seen, &input).map(|unlocked| (unlocked, header));
        let ((keys, way), header) = blocking(task).await?;
        if let Err(error) = account.client.used(&way).await {
            tracing::warn!(error = %error, "device.encryption.used.failed");
        }
        // A key that never followed the one of this device belongs to other records.
        let ring = Ring::new(keys, &retired);
        memory.seen = header.epoch;
        self.open(&account, ring, memory).await
    }

    /// The person says that the server is right about encryption being off.
    pub async fn believe_off(self: &Arc<Self>, server: &Url, token: &HeaderValue) -> Answer<()> {
        let account = self.account(server, token).await?;
        let _turn = self.turn.lock().await;
        if !matches!(&*account.state.read().await, State::Unproven) {
            return Err(changed().into());
        }
        self.forget(account.user, 0, false);
        self.look(&account).await
    }

    /// A server that keeps the vault of `epoch` after this device ended it is not believed.
    fn note_end(&self, user: UserId, epoch: i64) -> std::io::Result<()> {
        let file = self.memory(user);
        let mut memory = file.read()?;
        memory.seen = memory.seen.max(epoch) + 1;
        file.write(&memory)
    }

    /// Deletes what the device has of an account. `seen` stays, so that the server cannot say at
    /// the next sign-in that the account was never encrypted, or bring back a vault that ended.
    fn forget(&self, user: UserId, seen: i64, is_off: bool) {
        self.secrets.delete(&user.to_string());
        self.delete_database(user);
        let memory = Memory {
            seen,
            is_off,
            ..Memory::default()
        };
        let memory = self.memory(user).write(&memory);
        if let Err(error) = memory {
            tracing::warn!(error = %error, "device.memory.write.failed");
        }
    }

    /// Replaces the key. The sync seals everything again.
    pub async fn replace_key(
        self: &Arc<Self>,
        server: &Url,
        token: &HeaderValue,
        input: NewKeyRequest,
    ) -> Answer<()> {
        let (account, open) = self.opened(server, token).await?;
        let _turn = self.turn.lock().await;
        if !open.sync.is_ready().await? {
            return Err(changed().into());
        }
        let vault = account.client.vault().await?.ok_or_else(changed)?;
        let mut memory = self.memory(account.user).read().map_err(folder_failed)?;
        let (keys, slots) = new_keys(input).await?;
        let old = &open.sync.ring.current;
        let seen = Some(memory.seen);
        let rotated = keys.rotate(&mut OsRandom, old, &vault.header, slots, seen, None);
        let (rotation, header) = rotated.map_err(|error| refused(&error))?;
        account.client.rotate(&rotation).await?;
        // First of all, so that the server cannot go back to the old key when the rest fails.
        memory.seen = header.epoch;
        self.memory(account.user)
            .write(&memory)
            .map_err(folder_failed)?;
        let retired = account.client.retired().await?;
        drop(open);
        self.open(&account, Ring::new(keys, &retired), memory).await
    }

    /// Adds a way to unlock, or puts it in the place of the one of its kind.
    pub async fn add_way(
        self: &Arc<Self>,
        server: &Url,
        token: &HeaderValue,
        input: UnlockRequest,
    ) -> Answer<()> {
        let (account, open) = self.opened(server, token).await?;
        let _turn = self.turn.lock().await;
        let vault = account.client.vault().await?.ok_or_else(changed)?;
        let keys = open.sync.ring.current.clone();
        let mut memory = self.memory(account.user).read().map_err(folder_failed)?;
        let seen = Some(memory.seen);
        let task = move || {
            let kind = slot_kind(input.kind);
            let known = vault.header.slots.iter().find(|slot| slot.kind == kind);
            let id = known.map_or_else(|| new_id(&mut OsRandom), |slot| slot.id.clone());
            let slot = make_slot(&keys, &id, input.kind, &input.secret)?;
            let change = keys.change(&vault.header, seen);
            let change = if known.is_some() {
                change.replace(slot)
            } else {
                change.insert(slot)
            };
            change.finish().map_err(|error| refused(&error))
        };
        let (change, header) = blocking(task).await?;
        account.client.change(&change).await?;
        memory.seen = header.epoch;
        Ok(self
            .memory(account.user)
            .write(&memory)
            .map_err(folder_failed)?)
    }

    pub async fn remove_way(
        self: &Arc<Self>,
        server: &Url,
        token: &HeaderValue,
        id: &str,
    ) -> Answer<()> {
        let (account, open) = self.opened(server, token).await?;
        let _turn = self.turn.lock().await;
        let vault = account.client.vault().await?.ok_or_else(changed)?;
        let slots = &vault.header.slots;
        let is_recovery = slots
            .iter()
            .any(|slot| slot.id == id && slot.kind == SlotKind::RecoveryKey);
        if is_recovery {
            return Err(DomainError::business_rule(
                "An encrypted account needs its recovery key. Make a new one instead.",
                "RECOVERY_KEY_NEEDED",
            )
            .into());
        }
        let mut memory = self.memory(account.user).read().map_err(folder_failed)?;
        let keys = &open.sync.ring.current;
        let change = keys.change(&vault.header, Some(memory.seen)).remove(id);
        let (change, header) = change.finish().map_err(|error| refused(&error))?;
        account.client.change(&change).await?;
        memory.seen = header.epoch;
        Ok(self
            .memory(account.user)
            .write(&memory)
            .map_err(folder_failed)?)
    }

    /// Keeps the server's answer to who is signed in, for a start without the server.
    pub async fn keep_person(&self, answer: &[u8]) {
        if let Some(open) = self.current().await
            && let Ok(answer) = serde_json::from_slice(answer)
            && let Err(error) = open.sync.store.set_note(PERSON, answer).await
        {
            tracing::warn!(error = %error, "device.person.keep.failed");
        }
    }

    pub async fn person(self: &Arc<Self>, server: &Url, token: &HeaderValue) -> Option<Value> {
        self.account(server, token).await.ok()?;
        let open = self.current().await?;
        open.sync.store.note(PERSON).await.ok()?
    }

    async fn current(&self) -> Option<Arc<Open>> {
        let account = self.account.read().await.clone()?;
        match &*account.state.read().await {
            State::Open(open) => Some(Arc::clone(open)),
            _ => None,
        }
    }

    /// Copilot on this device, once the account is unlocked and its data is here.
    pub async fn local(self: &Arc<Self>, server: &Url, token: &HeaderValue) -> Answer<Arc<Local>> {
        let (_, open) = self.opened(server, token).await?;
        if !open.sync.is_ready().await? {
            return Err(changed().into());
        }
        Ok(Arc::clone(&open.local))
    }

    async fn opened(
        self: &Arc<Self>,
        server: &Url,
        token: &HeaderValue,
    ) -> Answer<(Arc<Account>, Arc<Open>)> {
        let account = self.account(server, token).await?;
        let State::Open(open) = account.state.read().await.clone() else {
            return Err(DomainError::business_rule(
                "Unlock the account first.",
                "ENCRYPTION_LOCKED",
            )
            .into());
        };
        Ok((account, open))
    }

    /// Forget the account on a server change (`None`) or when its own session ends.
    /// A password unlock also ends a temporary session, leaving this one in use.
    pub async fn sign_out(self: &Arc<Self>, token: Option<&HeaderValue>) {
        let _turn = self.turn.lock().await;
        let matches =
            |account: &mut Arc<Account>| token.is_none_or(|token| account.client.token() == *token);
        let Some(account) = self.account.write().await.take_if(matches) else {
            return;
        };
        self.set_state(&account, State::Unknown).await;
        let memory = self.memory(account.user).read().unwrap_or_default();
        self.forget(account.user, memory.seen, memory.is_off);
    }
}

fn random_key() -> StoreKey {
    // The generator of the vault, which has the size of the key.
    *RecoveryKey::generate(&mut OsRandom).bytes()
}

fn refused(error: &VaultError) -> DomainError {
    DomainError::business_rule(error.to_string(), "VAULT_REFUSED")
}

fn changed() -> DomainError {
    DomainError::business_rule(
        "Encryption changed in the meantime. Load it again.",
        "ENCRYPTION_PHASE",
    )
}

fn folder_failed(error: std::io::Error) -> DomainError {
    DomainError::internal("device.folder.failed", error)
}
