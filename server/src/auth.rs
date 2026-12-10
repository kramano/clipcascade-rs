//! HTTP authentication's trusted boundary around the verified synchronous Core.
//!
//! A bounded mailbox orders credential commits, session admission and revocation.
//! Password work runs outside that mailbox; its result must still match the current
//! durable account identity and credential version before a login is registered.
//! The owner awaits only its local SQLite store, never client/network I/O. A queued
//! mutation completes even if its HTTP request is cancelled while awaiting a reply.
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fmt,
    str::FromStr,
    sync::Arc,
    time::Duration,
};

use crate::delivery::{
    Authorization, Network, OpenedSocket, Socket, SocketHandle, SocketId, TargetedPublication,
    Ticket,
};
use bytes::Bytes;

use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use axum_login::{AuthUser, AuthnBackend};
use clipcascade_rs::state::{AuthEventId, Capabilities, Core, UserId};
use sha3::{Digest, Sha3_512};
use sqlx::{ConnectOptions, Row, SqlitePool, sqlite::SqliteConnectOptions};
use tokio::{
    sync::{Semaphore, mpsc, oneshot},
    time::{Instant, MissedTickBehavior},
};

#[path = "auth_sessions.rs"]
mod durable;
use durable::{admit_session, restore_session, revoke_session};
#[path = "account_lifecycle.rs"]
mod lifecycle;
use lifecycle::NewAccount;
pub use lifecycle::Settings as LifecycleSettings;

const MAILBOX_CAPACITY: usize = 128;
const HASH_CONCURRENCY: usize = 4;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("authentication storage failed")]
    Storage(#[from] sqlx::Error),
    #[error("authentication migration failed")]
    Migration(#[from] sqlx::migrate::MigrateError),
    #[error("password operation failed")]
    Password,
    #[error("authentication service is closed")]
    Closed,
    #[error("socket belongs to another server instance")]
    ForeignSocket,
    #[error("authentication identity space exhausted")]
    Exhausted,
    #[error("empty database requires valid bootstrap credentials")]
    Bootstrap,
    #[error("invalid authentication configuration or stored account")]
    InvalidConfiguration,
    #[error("durable account no longer matches the registry")]
    AccountChanged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    User,
    Admin,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "USER",
            Self::Admin => "ADMIN",
        }
    }
}

/// Only constructed from the current registry; no wire identifier becomes a User.
#[derive(Clone)]
pub struct User {
    pub login_id: usize,
    auth_id: String,
    pub account_id: u64,
    pub username: String,
    pub role: Role,
    password_hash: String,
}

impl fmt::Debug for User {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("User")
            .field("login_id", &self.login_id)
            .field("account_id", &self.account_id)
            .field("role", &self.role)
            .finish_non_exhaustive()
    }
}

impl AuthUser for User {
    type Id = String;

    fn id(&self) -> Self::Id {
        self.auth_id.clone()
    }

    fn session_auth_hash(&self) -> &[u8] {
        self.password_hash.as_bytes()
    }
}

pub struct Credentials {
    pub username: String,
    /// SHA3-512 hexadecimal digest sent by the normal client, not its raw password.
    pub password: String,
    pub client_ip: std::net::IpAddr,
}

pub struct Registration {
    pub username: String,
    pub password: String,
    pub role: String,
    pub enabled: bool,
}

pub struct Bootstrap {
    pub username: String,
    /// Raw password from a private file; converted to the client's wire digest.
    pub password: String,
}

#[derive(Debug)]
pub enum LogoutScope {
    CurrentUser,
    User(String),
    All,
}

#[derive(Debug, PartialEq, Eq)]
pub enum LogoutResult {
    LoggedOut(String),
    Unauthorized,
    Forbidden,
    InvalidUsername,
    NotFound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mutation {
    Applied,
    Unauthorized,
    Forbidden,
    Invalid,
    RoleMustBeUser,
    AdminCannotBeDeleted,
}

#[derive(Clone)]
struct Account {
    id: u64,
    username: String,
    password_hash: String,
    role: Role,
    enabled: bool,
    version: i64,
}

// Possession requires successful verification; this type never crosses HTTP.
struct VerifiedAccount(Account);

struct VerifiedLogin {
    account: VerifiedAccount,
    ticket: clipcascade_rs::lockout::Ticket,
    owner: mpsc::Sender<Command>,
    activity: crate::login_policy::LoginActivity,
}

struct Registry {
    core: Core,
    policy: crate::login_policy::Policy,
    network: Network,
    p2p: crate::p2p_network::Network,
    accounts: HashMap<u64, Account>,
    // Only live names are reserved; stable IDs prevent stale-cookie aliasing.
    reserved_names: HashSet<String>,
    // Retained until HTTP observes expiry, matching the memory-session principal registry.
    session_principals: HashSet<usize>,
    deadlines: HashMap<usize, Instant>,
    expirations: BTreeSet<(Instant, usize)>,
    ttl: Duration,
    next_event: u64,
    persistent: bool,
    lifecycle: LifecycleSettings,
    #[cfg(test)]
    commit_gate: Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>,
    bindings: HashMap<String, usize>,
    tokens: HashMap<usize, String>,
}

impl Registry {
    fn new(accounts: HashMap<u64, Account>, ttl: Duration) -> Self {
        Self {
            core: Core::default(),
            policy: crate::login_policy::Policy::new(crate::login_policy::defaults()),
            network: Network::default(),
            p2p: Default::default(),
            reserved_names: accounts
                .values()
                .map(|a| a.username.to_uppercase())
                .collect(),
            accounts,
            session_principals: HashSet::new(),
            deadlines: HashMap::new(),
            expirations: BTreeSet::new(),
            ttl,
            next_event: 0,
            persistent: false,
            lifecycle: LifecycleSettings::default(),
            #[cfg(test)]
            commit_gate: None,
            bindings: HashMap::new(),
            tokens: HashMap::new(),
        }
    }

    fn account_named(&self, username: &str) -> Option<&Account> {
        self.accounts.values().find(|a| a.username == username)
    }

    fn admit(&mut self, verified: VerifiedAccount, now: Instant) -> Result<Option<User>, Error> {
        let old = verified.0;
        let Some(current) = self.accounts.get(&old.id) else {
            return Ok(None);
        };
        if !current.enabled || current.version != old.version {
            return Ok(None);
        }
        let next = self.next_event.checked_add(1).ok_or(Error::Exhausted)?;
        let deadline = now.checked_add(self.ttl).ok_or(Error::Exhausted)?;
        let registration = self.core.register_login(UserId(old.id), AuthEventId(next));
        let id = registration.id.ok_or(Error::Exhausted)?;
        self.next_event = next;
        let token = tower_sessions::session::Id::default().to_string();
        self.bindings.insert(token.clone(), id.0);
        self.tokens.insert(id.0, token);
        self.session_principals.insert(id.0);
        self.deadlines.insert(id.0, deadline);
        self.expirations.insert((deadline, id.0));
        Ok(self.current_user(id.0, now))
    }

    /// WebSocket traffic cannot renew the HTTP store's inactivity deadline.
    /// It checks the existing Core login without cloning a user or touching TTL.
    fn login_is_current(&mut self, id: usize, now: Instant) -> bool {
        let Some(deadline) = self.deadlines.get(&id) else {
            return false;
        };
        if *deadline <= now {
            self.revoke(id);
            return false;
        }
        self.core.logins().get(id).is_some_and(|login| {
            login.valid
                && self
                    .accounts
                    .get(&login.user.0)
                    .is_some_and(|account| account.enabled)
        })
    }

    fn current_account(&mut self, id: usize, now: Instant) -> Option<&Account> {
        let deadline = self.deadlines.get_mut(&id)?;
        if *deadline <= now {
            self.revoke(id);
            return None;
        }
        let login = self.core.logins().get(id)?;
        if !login.valid {
            return None;
        }
        let account = self.accounts.get(&login.user.0)?;
        if !account.enabled {
            return None;
        }
        let renewed = now.checked_add(self.ttl)?;
        self.expirations.remove(&(*deadline, id));
        self.expirations.insert((renewed, id));
        *deadline = renewed;
        Some(account)
    }

    fn current_user(&mut self, id: usize, now: Instant) -> Option<User> {
        let auth_id = self.tokens.get(&id)?.clone();
        let account = self.current_account(id, now)?;
        Some(User {
            auth_id,
            login_id: id,
            account_id: account.id,
            username: account.username.clone(),
            role: account.role,
            password_hash: account.password_hash.clone(),
        })
    }

    fn revoke(&mut self, id: usize) {
        self.p2p.revoke_login(id);
        self.network.revoke_login(&mut self.core, id);
        if let Some(deadline) = self.deadlines.remove(&id) {
            self.expirations.remove(&(deadline, id));
        }
    }

    fn revoke_account(&mut self, id: u64) {
        self.p2p.revoke_user(id);
        self.network.revoke_user(&mut self.core, id);
        self.deadlines.retain(|login, deadline| {
            let valid = self.core.logins().get(*login).is_some_and(|row| row.valid);
            if !valid {
                self.expirations.remove(&(*deadline, *login));
            }
            valid
        });
    }

    fn replace_password(&mut self, id: u64, password_hash: String, version: i64) {
        self.revoke_account(id);
        if let Some(account) = self.accounts.get_mut(&id) {
            account.password_hash = password_hash;
            account.version = version;
        }
    }

    fn delete(&mut self, id: u64) {
        self.revoke_account(id);
        self.accounts.remove(&id);
    }

    fn expire(&mut self, now: Instant) {
        while let Some(&(deadline, id)) = self.expirations.first() {
            if deadline > now {
                break;
            }
            self.revoke(id);
        }
    }
}

pub enum AccountChange {
    Rename(String),
    Enabled(bool),
}

type Reply<T> = oneshot::Sender<Result<T, Error>>;

enum Command {
    #[cfg(test)]
    CommitGate(oneshot::Sender<()>, oneshot::Receiver<()>, Reply<()>),
    #[cfg(test)]
    Snapshot(String, Reply<Option<Account>>),
    Attempt(
        String,
        std::net::IpAddr,
        Reply<
            Option<(
                Account,
                clipcascade_rs::lockout::Ticket,
                crate::login_policy::LoginActivity,
            )>,
        >,
    ),
    Admit(VerifiedLogin, Reply<Option<User>>),
    Unlock(usize, String, Reply<Mutation>),
    #[cfg(test)]
    PolicyTime(u64, usize, Reply<()>),
    Current(usize, Reply<Option<User>>),
    Restore(String, Reply<Option<User>>),
    Revoke(usize, Reply<()>),
    Logout(usize, LogoutScope, Reply<LogoutResult>),
    Create {
        actor: usize,
        new: NewAccount,
        reply: Reply<Mutation>,
    },
    Delete(usize, String, Reply<Mutation>),
    ChangeAccount(usize, String, AccountChange, Reply<Mutation>),
    Password {
        actor: usize,
        target: Option<String>,
        password_hash: String,
        reply: Reply<Mutation>,
    },
    P2pOpen(
        usize,
        crate::p2p_network::Settings,
        Reply<Option<crate::p2p_network::Socket>>,
    ),
    P2pText(crate::p2p_network::Authorization, String, Reply<()>),
    P2pAdmit(
        crate::p2p_network::Authorization,
        Reply<Option<crate::p2p_network::Ticket>>,
    ),
    SocketOpen(usize, Reply<Option<OpenedSocket>>),
    SocketConnect(SocketId, bool, Option<u64>, Capabilities, Reply<bool>),
    SocketSubscribe(SocketId, String, Reply<bool>),
    SocketUnsubscribe(SocketId, String, Reply<bool>),
    SocketPublish(SocketId, Bytes, Option<u64>, Reply<bool>),
    SocketTargeted(SocketId, TargetedPublication, Reply<bool>),
    Recipients(usize, Reply<Option<serde_json::Value>>),
    SocketControl(SocketId, Bytes, bool, Reply<bool>),
    SocketDisconnect(SocketId, Option<Reply<()>>),
    SocketAdmit(SocketId, Authorization, Reply<Option<Ticket>>),
    #[cfg(test)]
    SocketAbsent(SocketId, Reply<bool>),
    CloseSockets(Reply<()>),
    Stop(Reply<()>),
}

#[cfg(test)]
struct VerificationGate {
    username: String,
    reached: oneshot::Sender<()>,
    resume: oneshot::Receiver<()>,
}

#[derive(Clone)]
pub struct Backend {
    tx: mpsc::Sender<Command>,
    hash_slots: Arc<Semaphore>,
    #[cfg(test)]
    verification_gate: Arc<tokio::sync::Mutex<Option<VerificationGate>>>,
    pub(crate) sessions: crate::sessions::Store,
    #[cfg(test)]
    owner_abort: tokio::task::AbortHandle,
}

impl Backend {
    #[cfg(test)]
    pub async fn open(
        database_url: &str,
        bootstrap: Option<Bootstrap>,
        ttl: Duration,
    ) -> Result<Self, Error> {
        Self::open_with_persistence(database_url, bootstrap, ttl, false).await
    }

    #[cfg(test)]
    pub async fn open_with_persistence(
        database_url: &str,
        bootstrap: Option<Bootstrap>,
        ttl: Duration,
        persistent: bool,
    ) -> Result<Self, Error> {
        Self::open_with_policy(
            database_url,
            bootstrap,
            ttl,
            persistent,
            crate::login_policy::defaults(),
        )
        .await
    }

    #[cfg(test)]
    pub async fn open_with_policy(
        database_url: &str,
        bootstrap: Option<Bootstrap>,
        ttl: Duration,
        persistent: bool,
        policy: clipcascade_rs::lockout::Config,
    ) -> Result<Self, Error> {
        Self::open_with_lifecycle(
            database_url,
            bootstrap,
            ttl,
            persistent,
            policy,
            LifecycleSettings::default(),
        )
        .await
    }

    pub async fn open_with_lifecycle(
        database_url: &str,
        bootstrap: Option<Bootstrap>,
        ttl: Duration,
        persistent: bool,
        policy: clipcascade_rs::lockout::Config,
        lifecycle: LifecycleSettings,
    ) -> Result<Self, Error> {
        if !crate::login_policy::valid_config(policy)
            || ttl.is_zero()
            || Instant::now().checked_add(ttl).is_none()
        {
            return Err(Error::InvalidConfiguration);
        }
        let options = SqliteConnectOptions::from_str(database_url)?
            .create_if_missing(true)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5))
            .synchronous(sqlx::sqlite::SqliteSynchronous::Full)
            .disable_statement_logging();
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await?;
        sqlx::migrate!("./migrations").run(&pool).await?;
        if !persistent {
            // Disabling persistence is a durable boundary, including after crashes.
            let mut tx = pool.begin().await?;
            sqlx::query("DELETE FROM session_grants")
                .execute(&mut *tx)
                .await?;
            sqlx::query("DELETE FROM tower_sessions")
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
        }
        let sessions = if persistent {
            crate::sessions::Store::Sql(tower_sessions_sqlx_store::SqliteStore::new(pool.clone()))
        } else {
            crate::sessions::Store::Memory(tower_sessions_moka_store::MokaStore::new(None))
        };
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
            .fetch_one(&pool)
            .await?;
        if count == 0 {
            let bootstrap = bootstrap.ok_or(Error::Bootstrap)?;
            if !valid_username(&bootstrap.username) || bootstrap.password.is_empty() {
                return Err(Error::Bootstrap);
            }
            let digest = hex::encode(Sha3_512::digest(bootstrap.password.as_bytes()));
            let hash = tokio::task::spawn_blocking(move || hash_password(&digest))
                .await
                .map_err(|_| Error::Password)??;
            lifecycle::insert(
                &pool,
                lifecycle,
                &NewAccount {
                    username: bootstrap.username,
                    password_hash: hash,
                    role: Role::Admin,
                    enabled: true,
                    ip: None,
                },
            )
            .await?
            .ok_or(Error::InvalidConfiguration)?;
        }
        lifecycle::purge(&pool, lifecycle.purge_before).await?;
        let mut accounts = HashMap::new();
        for row in sqlx::query(
            "SELECT id,username,password_hash,role,enabled,credential_version FROM users",
        )
        .fetch_all(&pool)
        .await?
        {
            let id: i64 = row.try_get("id")?;
            let role: String = row.try_get("role")?;
            let account = Account {
                id: u64::try_from(id).map_err(|_| Error::InvalidConfiguration)?,
                username: row.try_get("username")?,
                password_hash: row.try_get("password_hash")?,
                role: match role.as_str() {
                    "ADMIN" => Role::Admin,
                    "USER" => Role::User,
                    _ => return Err(Error::InvalidConfiguration),
                },
                enabled: row.try_get("enabled")?,
                version: row.try_get("credential_version")?,
            };
            accounts.insert(account.id, account);
        }
        let (tx, rx) = mpsc::channel(MAILBOX_CAPACITY);
        let mut registry = Registry::new(accounts, ttl);
        registry.persistent = persistent;
        registry.lifecycle = lifecycle;
        registry.policy = crate::login_policy::Policy::new(policy);
        let task = tokio::spawn(owner(pool, registry, sessions.clone(), rx));
        #[cfg(not(test))]
        drop(task);
        Ok(Self {
            tx,
            hash_slots: Arc::new(Semaphore::new(HASH_CONCURRENCY)),
            #[cfg(test)]
            verification_gate: Arc::default(),
            sessions,
            #[cfg(test)]
            owner_abort: task.abort_handle(),
        })
    }

    pub async fn get_user(&self, login: &usize) -> Result<Option<User>, Error> {
        self.request(|reply| Command::Current(*login, reply)).await
    }

    pub(crate) fn same_owner(&self, other: &Backend) -> bool {
        self.tx.same_channel(&other.tx)
    }

    fn check_socket(&self, socket: &SocketHandle) -> Result<(), Error> {
        if socket.belongs_to(self) {
            Ok(())
        } else {
            Err(Error::ForeignSocket)
        }
    }

    async fn request<T>(&self, command: impl FnOnce(Reply<T>) -> Command) -> Result<T, Error> {
        let (tx, rx) = oneshot::channel();
        self.tx.send(command(tx)).await.map_err(|_| Error::Closed)?;
        rx.await.map_err(|_| Error::Closed)?
    }

    async fn verify_credentials(&self, creds: Credentials) -> Result<Option<VerifiedLogin>, Error> {
        let attempt = self
            .request(|reply| Command::Attempt(creds.username, creds.client_ip, reply))
            .await?;
        let Some((account, ticket, activity)) = attempt else {
            return Ok(None);
        };
        let permit = self
            .hash_slots
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| Error::Closed)?;
        let owner = self.tx.clone();
        let verified = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let hash = PasswordHash::new(&account.password_hash).map_err(|_| Error::Password)?;
            Ok(Argon2::default()
                .verify_password(creds.password.as_bytes(), &hash)
                .is_ok()
                .then_some(VerifiedLogin {
                    account: VerifiedAccount(account),
                    ticket,
                    owner,
                    activity,
                }))
        })
        .await
        .map_err(|_| Error::Password)?;
        #[cfg(test)]
        if let Ok(Some(login)) = &verified {
            let gate = {
                let mut held = self.verification_gate.lock().await;
                if held
                    .as_ref()
                    .is_some_and(|gate| gate.username == login.account.0.username)
                {
                    held.take()
                } else {
                    None
                }
            };
            if let Some(gate) = gate {
                let _ = gate.reached.send(());
                let _ = gate.resume.await;
            }
        }
        verified
    }

    #[cfg(test)]
    pub async fn hold_verification(
        &self,
        username: &str,
    ) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (reached_tx, reached_rx) = oneshot::channel();
        let (resume_tx, resume_rx) = oneshot::channel();
        *self.verification_gate.lock().await = Some(VerificationGate {
            username: username.into(),
            reached: reached_tx,
            resume: resume_rx,
        });
        (reached_rx, resume_tx)
    }

    async fn admit(&self, verified: VerifiedLogin) -> Result<Option<User>, Error> {
        if !self.tx.same_channel(&verified.owner) {
            return Ok(None);
        }
        self.request(|reply| Command::Admit(verified, reply)).await
    }

    async fn password_hash(&self, password: String) -> Result<String, Error> {
        let permit = self
            .hash_slots
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| Error::Closed)?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            hash_password(&password)
        })
        .await
        .map_err(|_| Error::Password)?
    }

    #[cfg(test)]
    pub async fn create_user(
        &self,
        actor: usize,
        username: String,
        password: String,
        role: String,
        enabled: bool,
    ) -> Result<Mutation, Error> {
        self.create_user_from(
            actor,
            Registration {
                username,
                password,
                role,
                enabled,
            },
            None,
        )
        .await
    }

    pub async fn create_user_from(
        &self,
        actor: usize,
        request: Registration,
        ip: Option<std::net::IpAddr>,
    ) -> Result<Mutation, Error> {
        let Registration {
            username,
            password,
            role,
            enabled,
        } = request;
        let Some(user) = self.get_user(&actor).await? else {
            return Ok(Mutation::Unauthorized);
        };
        if user.role != Role::Admin {
            return Ok(Mutation::Forbidden);
        }
        if role == "ADMIN" {
            return Ok(Mutation::RoleMustBeUser);
        }
        if !valid_username(&username) || password.is_empty() || role != "USER" {
            return Ok(Mutation::Invalid);
        }
        let password_hash = self.password_hash(password).await?;
        self.request(|reply| Command::Create {
            actor,
            new: NewAccount {
                username,
                password_hash,
                role: Role::User,
                enabled,
                ip,
            },
            reply,
        })
        .await
    }

    pub async fn unlock_user(&self, actor: usize, username: String) -> Result<Mutation, Error> {
        self.request(|reply| Command::Unlock(actor, username, reply))
            .await
    }

    #[cfg(test)]
    pub async fn policy_time(&self, now: u64, cleanup_budget: usize) {
        self.request(|reply| Command::PolicyTime(now, cleanup_budget, reply))
            .await
            .unwrap();
    }

    pub async fn delete_user(&self, actor: usize, username: String) -> Result<Mutation, Error> {
        self.request(|reply| Command::Delete(actor, username, reply))
            .await
    }

    pub async fn change_account(
        &self,
        actor: usize,
        username: String,
        change: AccountChange,
    ) -> Result<Mutation, Error> {
        self.request(|reply| Command::ChangeAccount(actor, username, change, reply))
            .await
    }

    /// None targets the authenticated account; Some is the administrator operation.
    pub async fn change_password(
        &self,
        actor: usize,
        target: Option<String>,
        password: String,
    ) -> Result<Mutation, Error> {
        let Some(user) = self.get_user(&actor).await? else {
            return Ok(Mutation::Unauthorized);
        };
        if target.is_some() && user.role != Role::Admin {
            return Ok(Mutation::Forbidden);
        }
        if password.is_empty() || target.as_ref().is_some_and(|name| !valid_username(name)) {
            return Ok(Mutation::Invalid);
        }
        let password_hash = self.password_hash(password).await?;
        self.request(|reply| Command::Password {
            actor,
            target,
            password_hash,
            reply,
        })
        .await
    }

    pub async fn revoke_login(&self, login: usize) -> Result<(), Error> {
        self.request(|reply| Command::Revoke(login, reply)).await
    }

    pub async fn logout_sessions(
        &self,
        actor: usize,
        scope: LogoutScope,
    ) -> Result<LogoutResult, Error> {
        self.request(|reply| Command::Logout(actor, scope, reply))
            .await
    }

    /// Reserve under the authority owner before handing an upgrade to Axum.
    pub async fn open_p2p(
        &self,
        login: usize,
        settings: crate::p2p_network::Settings,
    ) -> Result<Option<crate::p2p_network::Socket>, Error> {
        self.request(|reply| Command::P2pOpen(login, settings, reply))
            .await
    }

    pub(crate) async fn p2p_text(
        &self,
        authorization: crate::p2p_network::Authorization,
        text: String,
    ) -> Result<(), Error> {
        self.request(|reply| Command::P2pText(authorization, text, reply))
            .await
    }

    pub(crate) async fn admit_p2p(
        &self,
        authorization: crate::p2p_network::Authorization,
    ) -> Result<Option<crate::p2p_network::Ticket>, Error> {
        self.request(|reply| Command::P2pAdmit(authorization, reply))
            .await
    }

    /// Reserve before upgrading so revocation closes sockets still awaiting CONNECT.
    pub async fn open_socket(&self, login: usize) -> Result<Option<Socket>, Error> {
        Ok(self
            .request(|reply| Command::SocketOpen(login, reply))
            .await?
            .map(|opened| Socket::new(opened, self.clone())))
    }

    #[cfg(test)]
    pub async fn connect_socket(
        &self,
        socket: &SocketHandle,
        no_self_echo: bool,
        receive_limit: Option<u64>,
    ) -> Result<bool, Error> {
        self.connect_socket_with_capabilities(
            socket,
            no_self_echo,
            receive_limit,
            Capabilities {
                binary: false,
                recipient_updates: false,
            },
        )
        .await
    }

    pub async fn connect_socket_with_capabilities(
        &self,
        socket: &SocketHandle,
        no_self_echo: bool,
        receive_limit: Option<u64>,
        capabilities: Capabilities,
    ) -> Result<bool, Error> {
        self.check_socket(socket)?;
        self.request(|reply| {
            Command::SocketConnect(
                socket.id(),
                no_self_echo,
                receive_limit,
                capabilities,
                reply,
            )
        })
        .await
    }

    pub async fn recipients(&self, login: usize) -> Result<Option<serde_json::Value>, Error> {
        self.request(|reply| Command::Recipients(login, reply))
            .await
    }

    pub async fn publish_targeted_socket(
        &self,
        socket: &SocketHandle,
        publication: TargetedPublication,
    ) -> Result<bool, Error> {
        self.check_socket(socket)?;
        self.request(|reply| Command::SocketTargeted(socket.id(), publication, reply))
            .await
    }

    pub async fn subscribe_socket(&self, socket: &SocketHandle, id: String) -> Result<bool, Error> {
        self.check_socket(socket)?;
        self.request(|reply| Command::SocketSubscribe(socket.id(), id, reply))
            .await
    }

    pub async fn unsubscribe_socket(
        &self,
        socket: &SocketHandle,
        id: String,
    ) -> Result<bool, Error> {
        self.check_socket(socket)?;
        self.request(|reply| Command::SocketUnsubscribe(socket.id(), id, reply))
            .await
    }

    pub async fn publish_socket(
        &self,
        socket: &SocketHandle,
        body: Bytes,
        size: Option<u64>,
    ) -> Result<bool, Error> {
        self.check_socket(socket)?;
        self.request(|reply| Command::SocketPublish(socket.id(), body, size, reply))
            .await
    }

    pub async fn queue_control(
        &self,
        socket: &SocketHandle,
        bytes: Bytes,
        close_after: bool,
    ) -> Result<bool, Error> {
        self.check_socket(socket)?;
        self.request(|reply| Command::SocketControl(socket.id(), bytes, close_after, reply))
            .await
    }

    pub async fn disconnect_socket(&self, socket: &SocketHandle) -> Result<(), Error> {
        self.check_socket(socket)?;
        self.request(|reply| Command::SocketDisconnect(socket.id(), Some(reply)))
            .await
    }

    pub(crate) fn disconnect_now(&self, id: SocketId) {
        // The lease has already set its out-of-band close watch. If this bounded
        // mailbox is full, the owner drains the lease's exact-ID close notification.
        let _ = self.tx.try_send(Command::SocketDisconnect(id, None));
    }

    pub(crate) async fn admit_write(
        &self,
        socket: &SocketHandle,
        authorization: Authorization,
    ) -> Result<Option<Ticket>, Error> {
        self.check_socket(socket)?;
        self.request(|reply| Command::SocketAdmit(socket.id(), authorization, reply))
            .await
    }

    #[cfg(test)]
    pub(crate) async fn test_socket_absent(&self, id: SocketId) -> bool {
        self.request(|reply| Command::SocketAbsent(id, reply))
            .await
            .unwrap()
    }

    pub async fn close_sockets(&self) -> Result<(), Error> {
        self.request(Command::CloseSockets).await
    }

    pub async fn shutdown(&self) -> Result<(), Error> {
        self.request(Command::Stop).await
    }
}

impl AuthnBackend for Backend {
    type User = User;
    type Credentials = Credentials;
    type Error = Error;

    async fn authenticate(&self, creds: Credentials) -> Result<Option<User>, Error> {
        match self.verify_credentials(creds).await? {
            Some(verified) => self.admit(verified).await,
            None => Ok(None),
        }
    }

    async fn get_user(&self, token: &String) -> Result<Option<User>, Error> {
        self.request(|reply| Command::Restore(token.clone(), reply))
            .await
    }
}

/// The login wire contract uses Java String.trim, not Unicode whitespace trim.
pub(crate) fn trim_login_username(value: &str) -> &str {
    value.trim_matches(|character| character <= '\u{20}')
}

fn valid_username(value: &str) -> bool {
    // Deliberately reject names the Java registration endpoint accepts but its
    // login filter changes: every newly created account must remain addressable.
    value.len() <= crate::login_policy::MAX_USERNAME_BYTES
        && value == trim_login_username(value)
        && value.chars().any(|character| !java_whitespace(character))
}

// UserValidator uses String.isBlank(), whose Character.isWhitespace predicate
// differs from Unicode White_Space used by Rust. Java excludes NEL and the three
// non-breaking spaces, and includes the four ASCII information separators.
// https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/lang/Character.html#isWhitespace(int)
fn java_whitespace(character: char) -> bool {
    matches!(character, '\u{001c}'..='\u{001f}')
        || (character.is_whitespace()
            && !matches!(character, '\u{0085}' | '\u{00a0}' | '\u{2007}' | '\u{202f}'))
}

fn hash_password(password: &str) -> Result<String, Error> {
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|hash| hash.to_string())
        .map_err(|_| Error::Password)
}

async fn owner(
    pool: SqlitePool,
    mut registry: Registry,
    sessions: crate::sessions::Store,
    mut rx: mpsc::Receiver<Command>,
) {
    let mut updates = tokio::time::interval_at(
        Instant::now() + Duration::from_secs(20),
        Duration::from_secs(20),
    );
    updates.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut sweep = tokio::time::interval(Duration::from_secs(60));
    sweep.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        let command = tokio::select! {
            command = rx.recv() => match command { Some(command) => command, None => break },
            _ = updates.tick() => {
                registry.policy.cleanup(crate::login_policy::CLEANUP_BUDGET);
                registry.expire(Instant::now());
                registry.network.reap(&mut registry.core);
                registry.network.refresh_updates(&mut registry.core);
                continue;
            }
            _ = sweep.tick() => {
                if let Err(error) = sessions.cleanup().await {
                    eprintln!("Session cleanup failed: {error}");
                }
                if registry.persistent
                    && let Err(error) = durable::cleanup_grants(&pool).await {
                        eprintln!("Authorization cleanup failed: {error}");
                }
                registry.expire(Instant::now());
                registry.network.reap(&mut registry.core);
                registry.network.flush_updates(&mut registry.core);
                continue;
            }
        };
        registry.network.reap_pending(&mut registry.core);
        match command {
            #[cfg(test)]
            Command::CommitGate(reached, resume, reply) => {
                registry.commit_gate = Some((reached, resume));
                let _ = reply.send(Ok(()));
            }
            #[cfg(test)]
            Command::PolicyTime(now, budget, reply) => {
                registry.policy.set_time(now);
                registry.policy.cleanup(budget);
                let _ = reply.send(Ok(()));
            }
            #[cfg(test)]
            Command::Snapshot(username, reply) => {
                let _ = reply.send(Ok(registry.account_named(&username).cloned()));
            }
            Command::Attempt(username, ip, reply) => {
                let snapshot = if valid_username(&username) {
                    registry.policy.attempt(&username, ip).and_then(|ticket| {
                        registry
                            .account_named(&username)
                            .filter(|a| a.enabled)
                            .cloned()
                            .map(|a| (a, ticket, registry.policy.login_activity(&username, ip)))
                    })
                } else {
                    None
                };
                let _ = reply.send(Ok(snapshot));
            }
            Command::Admit(verified, reply) => {
                let old = &verified.account.0;
                let current = registry
                    .accounts
                    .get(&old.id)
                    .is_some_and(|a| a.enabled && a.version == old.version);
                // This owner cannot process attempt/unlock/cleanup/mutations between
                // policy success and registration (including the local SQL grant).
                let result = if current && registry.policy.success(verified.ticket) {
                    admit_session(&pool, &mut registry, verified.account, verified.activity).await
                } else {
                    Ok(None)
                };
                let _ = reply.send(result);
            }
            Command::Unlock(actor, username, reply) => {
                let result = match registry.current_user(actor, Instant::now()) {
                    None => Mutation::Unauthorized,
                    Some(user) if user.role != Role::Admin => Mutation::Forbidden,
                    Some(_) if valid_username(&username) && registry.policy.unlock(&username) => {
                        Mutation::Applied
                    }
                    Some(_) => Mutation::Invalid,
                };
                let _ = reply.send(Ok(result));
            }
            Command::Restore(token, reply) => {
                let _ = reply.send(restore_session(&pool, &mut registry, &token).await);
            }
            Command::Current(id, reply) => {
                let user = registry.current_user(id, Instant::now());
                if user.is_none() {
                    registry.session_principals.remove(&id);
                }
                let _ = reply.send(Ok(user));
            }
            Command::Revoke(id, reply) => {
                let _ = reply.send(revoke_session(&pool, &mut registry, id).await);
            }
            Command::Logout(actor, scope, reply) => {
                let _ = reply.send(logout_sessions(&pool, &mut registry, actor, scope).await);
            }
            Command::Create { actor, new, reply } => {
                let _ = reply.send(create(&pool, &mut registry, actor, new).await);
            }
            Command::ChangeAccount(actor, username, change, reply) => {
                let _ = reply
                    .send(change_account(&pool, &mut registry, actor, &username, change).await);
            }
            Command::Delete(actor, username, reply) => {
                let _ = reply.send(delete(&pool, &mut registry, actor, &username).await);
            }
            Command::Password {
                actor,
                target,
                password_hash,
                reply,
            } => {
                let _ = reply.send(
                    change_password(&pool, &mut registry, actor, target, password_hash).await,
                );
            }
            Command::P2pOpen(login, settings, reply) => {
                let now = Instant::now();
                let account = registry
                    .login_is_current(login, now)
                    .then(|| registry.core.logins()[login].user.0);
                let socket =
                    account.and_then(|account| registry.p2p.open(login, account, settings));
                let _ = reply.send(Ok(socket));
            }
            Command::P2pText(authorization, text, reply) => {
                registry.expire(Instant::now());
                registry.p2p.input(authorization, text);
                let _ = reply.send(Ok(()));
            }
            Command::P2pAdmit(authorization, reply) => {
                registry.expire(Instant::now());
                let ticket = registry.p2p.admit(authorization, &registry.deadlines);
                let _ = reply.send(Ok(ticket));
            }
            Command::SocketOpen(login, reply) => {
                let account = registry
                    .current_account(login, Instant::now())
                    .map(|account| account.id);
                let opened = account.and_then(|account| registry.network.open(login, account));
                let id = opened.as_ref().map(|socket| socket.id);
                if reply.send(Ok(opened)).is_err()
                    && let Some(id) = id
                {
                    registry.network.disconnect(&mut registry.core, id);
                }
            }
            Command::SocketConnect(id, no_self_echo, limit, capabilities, reply) => {
                let current = socket_current(&mut registry, id);
                let accepted = current
                    && registry.network.connect_with_capabilities(
                        &mut registry.core,
                        id,
                        no_self_echo,
                        limit,
                        capabilities,
                    );
                let _ = reply.send(Ok(accepted));
            }
            Command::SocketSubscribe(id, external, reply) => {
                let current = socket_current(&mut registry, id);
                let accepted =
                    current && registry.network.subscribe(&mut registry.core, id, external);
                let _ = reply.send(Ok(accepted));
            }
            Command::SocketUnsubscribe(id, external, reply) => {
                let current = socket_current(&mut registry, id);
                let accepted = current
                    && registry
                        .network
                        .unsubscribe(&mut registry.core, id, &external);
                let _ = reply.send(Ok(accepted));
            }
            Command::SocketPublish(id, body, size, reply) => {
                registry.expire(Instant::now());
                let current = socket_current(&mut registry, id);
                let accepted =
                    current && registry.network.publish(&mut registry.core, id, body, size);
                let _ = reply.send(Ok(accepted));
            }
            Command::SocketTargeted(id, publication, reply) => {
                registry.expire(Instant::now());
                let current = socket_current(&mut registry, id);
                let accepted = current
                    && registry
                        .network
                        .publish_targeted(&mut registry.core, id, publication);
                let _ = reply.send(Ok(accepted));
            }
            Command::Recipients(login, reply) => {
                registry.expire(Instant::now());
                let account = registry
                    .current_account(login, Instant::now())
                    .map(|a| a.id);
                let snapshot = account.map(|id| registry.network.discover(&registry.core, id));
                let _ = reply.send(Ok(snapshot));
            }
            Command::SocketControl(id, bytes, close_after, reply) => {
                let current = socket_current(&mut registry, id);
                let accepted = current
                    && registry
                        .network
                        .control(&mut registry.core, id, bytes, close_after);
                let _ = reply.send(Ok(accepted));
            }
            Command::SocketDisconnect(id, reply) => {
                registry.network.disconnect(&mut registry.core, id);
                if let Some(reply) = reply {
                    let _ = reply.send(Ok(()));
                }
            }
            Command::SocketAdmit(id, authorization, reply) => {
                // Check both endpoints without renewing an expired sender simply
                // because one of its old messages reached a recipient writer.
                registry.expire(Instant::now());
                registry.network.flush_updates(&mut registry.core);
                let current = socket_current(&mut registry, id);
                let ticket = current
                    .then(|| {
                        let target = registry.network.login(id)?;
                        let mut expires_at = *registry.deadlines.get(&target)?;
                        match authorization {
                            Authorization::Delivery { delivery, .. } => {
                                expires_at = expires_at
                                    .min(*registry.deadlines.get(&delivery.sender_login.0)?);
                            }
                            Authorization::Recipients { account, .. } => {
                                // A snapshot is current only while every listed
                                // peer remains authorized, not just its observer.
                                for peer in registry.core.discover(UserId(account)) {
                                    expires_at =
                                        expires_at.min(*registry.deadlines.get(&peer.login.0)?);
                                }
                            }
                            Authorization::Control => {}
                        }
                        registry
                            .network
                            .admit(&registry.core, id, authorization, expires_at)
                    })
                    .flatten();
                let _ = reply.send(Ok(ticket));
            }
            #[cfg(test)]
            Command::SocketAbsent(id, reply) => {
                let _ = reply.send(Ok(registry.network.socket_absent(id)));
            }
            Command::CloseSockets(reply) => {
                registry.p2p.close_all();
                registry.network.close_all(&mut registry.core);
                let _ = reply.send(Ok(()));
            }
            Command::Stop(reply) => {
                rx.close();
                registry.p2p.close_all();
                registry.network.close_all(&mut registry.core);
                pool.close().await;
                let _ = reply.send(Ok(()));
                return;
            }
        }
        registry.network.flush_updates(&mut registry.core);
    }
    registry.p2p.close_all();
    registry.network.close_all(&mut registry.core);
    pool.close().await;
}

fn socket_current(registry: &mut Registry, id: SocketId) -> bool {
    registry
        .network
        .login(id)
        .is_some_and(|login| registry.login_is_current(login, Instant::now()))
}

async fn logout_sessions(
    pool: &SqlitePool,
    registry: &mut Registry,
    actor: usize,
    scope: LogoutScope,
) -> Result<LogoutResult, Error> {
    let Some(user) = registry.current_user(actor, Instant::now()) else {
        return Ok(LogoutResult::Unauthorized);
    };
    if !matches!(scope, LogoutScope::CurrentUser) && user.role != Role::Admin {
        return Ok(LogoutResult::Forbidden);
    }
    let username = match scope {
        LogoutScope::All => {
            if registry.accounts.values().any(|a| a.version == i64::MAX) {
                return Err(Error::Exhausted);
            }
            let mut transaction = pool.begin().await?;
            sqlx::query("UPDATE users SET credential_version=credential_version+1")
                .execute(&mut *transaction)
                .await?;
            if registry.persistent {
                // Also discard anonymous CSRF records, as Java's global logout
                // does. A late middleware save still cannot restore a grant.
                sqlx::query("DELETE FROM tower_sessions")
                    .execute(&mut *transaction)
                    .await?;
            }
            transaction.commit().await?;
            #[cfg(test)]
            durable::after_commit(registry).await;
            let ids: Vec<_> = registry.accounts.keys().copied().collect();
            for id in ids {
                registry
                    .accounts
                    .get_mut(&id)
                    .expect("existing account")
                    .version += 1;
                registry.revoke_account(id);
            }
            return Ok(LogoutResult::LoggedOut(
                "All users have been logged out of all active sessions.".into(),
            ));
        }
        LogoutScope::CurrentUser => user.username,
        LogoutScope::User(username) => username,
    };
    if !valid_username(&username) {
        return Ok(LogoutResult::InvalidUsername);
    }
    let Some(account) = registry.account_named(&username) else {
        return Ok(LogoutResult::NotFound);
    };
    let id = account.id;
    let version = account.version.checked_add(1).ok_or(Error::Exhausted)?;
    let found = if registry.persistent {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM session_grants WHERE account_id=? AND credential_version=? AND expires_at_ns>?")
            .bind(id as i64).bind(account.version).bind(durable::wall_now()?)
            .fetch_one(pool).await? > 0
    } else {
        registry.session_principals.iter().any(|login| {
            registry
                .core
                .logins()
                .get(*login)
                .is_some_and(|row| row.user.0 == id)
        })
    };
    sqlx::query("UPDATE users SET credential_version=? WHERE id=?")
        .bind(version)
        .bind(id as i64)
        .execute(pool)
        .await?;
    #[cfg(test)]
    durable::after_commit(registry).await;
    registry
        .accounts
        .get_mut(&id)
        .expect("existing account")
        .version = version;
    registry.revoke_account(id);
    Ok(LogoutResult::LoggedOut(if found {
        format!("User '{username}' has been logged out of all active sessions.")
    } else {
        format!("No active sessions found for username: {username}")
    }))
}

async fn create(
    pool: &SqlitePool,
    registry: &mut Registry,
    actor: usize,
    new: NewAccount,
) -> Result<Mutation, Error> {
    let Some(user) = registry.current_user(actor, Instant::now()) else {
        return Ok(Mutation::Unauthorized);
    };
    if user.role != Role::Admin {
        return Ok(Mutation::Forbidden);
    }
    let reserved_name = new.username.to_uppercase();
    if new.role != Role::User
        || !valid_username(&new.username)
        || registry.reserved_names.contains(&reserved_name)
    {
        return Ok(Mutation::Invalid);
    }
    let Some(id) = lifecycle::insert(pool, registry.lifecycle, &new).await? else {
        return Ok(Mutation::Invalid);
    };
    #[cfg(test)]
    durable::after_commit(registry).await;
    registry.reserved_names.insert(reserved_name);
    registry.accounts.insert(
        id,
        Account {
            id,
            username: new.username,
            password_hash: new.password_hash,
            role: Role::User,
            enabled: new.enabled,
            version: 0,
        },
    );
    Ok(Mutation::Applied)
}

async fn delete(
    pool: &SqlitePool,
    registry: &mut Registry,
    actor: usize,
    username: &str,
) -> Result<Mutation, Error> {
    let Some(user) = registry.current_user(actor, Instant::now()) else {
        return Ok(Mutation::Unauthorized);
    };
    if user.role != Role::Admin {
        return Ok(Mutation::Forbidden);
    }
    let Some(target) = registry.account_named(username) else {
        return Ok(Mutation::Invalid);
    };
    if target.role == Role::Admin {
        return Ok(Mutation::AdminCannotBeDeleted);
    }
    let id = target.id;
    sqlx::query("DELETE FROM users WHERE id=?")
        .bind(id as i64)
        .execute(pool)
        .await?;
    #[cfg(test)]
    durable::after_commit(registry).await;
    registry.reserved_names.remove(&username.to_uppercase());
    registry.delete(id);
    Ok(Mutation::Applied)
}

async fn change_account(
    pool: &SqlitePool,
    registry: &mut Registry,
    actor: usize,
    username: &str,
    change: AccountChange,
) -> Result<Mutation, Error> {
    let Some(user) = registry.current_user(actor, Instant::now()) else {
        return Ok(Mutation::Unauthorized);
    };
    if user.role != Role::Admin {
        return Ok(Mutation::Forbidden);
    }
    if !valid_username(username) {
        return Ok(Mutation::Invalid);
    }
    let Some(account) = registry.account_named(username) else {
        return Ok(Mutation::Invalid);
    };
    let mut replacement = account.clone();
    match change {
        AccountChange::Rename(name) => {
            if !valid_username(&name) || registry.reserved_names.contains(&name.to_uppercase()) {
                return Ok(Mutation::Invalid);
            }
            replacement.username = name;
        }
        AccountChange::Enabled(enabled) => replacement.enabled = enabled,
    }
    replacement.version = account.version.checked_add(1).ok_or(Error::Exhausted)?;
    // One atomic statement preserves stable identity and bumps the version even
    // for a repeated status value. Failure leaves the registry/access untouched.
    let result = sqlx::query("UPDATE users SET username=?,enabled=?,credential_version=? WHERE id=? AND credential_version=?")
    .bind(&replacement.username)
    .bind(replacement.enabled)
    .bind(replacement.version)
    .bind(replacement.id as i64)
    .bind(account.version)
    .execute(pool)
    .await?;
    if result.rows_affected() != 1 {
        return Err(Error::AccountChanged);
    }
    // No await between the durable commit, revocation, registry update and reply.
    // The mailbox owner continues even when the HTTP receiver is cancelled.
    #[cfg(test)]
    durable::after_commit(registry).await;
    registry.reserved_names.remove(&username.to_uppercase());
    registry.revoke_account(replacement.id);
    registry
        .reserved_names
        .insert(replacement.username.to_uppercase());
    registry.accounts.insert(replacement.id, replacement);
    Ok(Mutation::Applied)
}

async fn change_password(
    pool: &SqlitePool,
    registry: &mut Registry,
    actor: usize,
    target: Option<String>,
    password_hash: String,
) -> Result<Mutation, Error> {
    let Some(user) = registry.current_user(actor, Instant::now()) else {
        return Ok(Mutation::Unauthorized);
    };
    if target.is_some() && user.role != Role::Admin {
        return Ok(Mutation::Forbidden);
    }
    let target = target.unwrap_or(user.username);
    let Some(account) = registry.account_named(&target) else {
        return Ok(Mutation::Invalid);
    };
    let id = account.id;
    let version = account.version.checked_add(1).ok_or(Error::Exhausted)?;
    sqlx::query(
        "UPDATE users SET password_hash=?,credential_version=?,password_changed_at=? WHERE id=?",
    )
    .bind(&password_hash)
    .bind(version)
    .bind(lifecycle::now_seconds())
    .bind(id as i64)
    .execute(pool)
    .await?;
    #[cfg(test)]
    durable::after_commit(registry).await;
    registry.replace_password(id, password_hash, version);
    Ok(Mutation::Applied)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const TTL: Duration = Duration::from_secs(60);

    #[test]
    fn username_validation_preserves_login_identity_and_rejects_blank_names() {
        // Retain the observed Java blank-name rules, but deliberately reject
        // names changed by login normalization rather than copy unreachable users.
        let cases = [
            ("", false),
            ("\0", false),
            ("\t", false),
            ("\n", false),
            ("\u{000b}", false),
            ("\u{000c}", false),
            ("\r", false),
            ("\u{001c}", false),
            ("\u{001d}", false),
            ("\u{001e}", false),
            ("\u{001f}", false),
            (" ", false),
            ("\u{0085}", true),
            ("\u{00a0}", true),
            ("\u{1680}", false),
            ("\u{2000}", false),
            ("\u{2007}", true),
            ("\u{200b}", true),
            ("\u{2028}", false),
            ("\u{2029}", false),
            ("\u{202f}", true),
            ("\u{205f}", false),
            ("\u{3000}", false),
            ("\u{feff}", true),
            ("😀", true),
            ("\tname\t", false),
            (" name", false),
            ("name ", false),
            ("\u{001c}\u{00a0}\u{001f}", false),
            ("\u{2003}\u{2028}", false),
        ];
        for (value, expected) in cases {
            assert_eq!(valid_username(value), expected, "{value:?}");
        }
    }

    fn digest(password: &str) -> String {
        hex::encode(Sha3_512::digest(password.as_bytes()))
    }

    fn credentials(username: &str, password: &str) -> Credentials {
        Credentials {
            client_ip: "127.0.0.1".parse().unwrap(),
            username: username.into(),
            password: digest(password),
        }
    }

    async fn open(url: &str) -> Backend {
        Backend::open(
            url,
            Some(Bootstrap {
                username: "admin".into(),
                password: "bootstrap secret".into(),
            }),
            TTL,
        )
        .await
        .unwrap()
    }

    async fn login(backend: &Backend, username: &str, password: &str) -> User {
        backend
            .authenticate(credentials(username, password))
            .await
            .unwrap()
            .unwrap()
    }

    async fn create_alice(backend: &Backend) -> (User, User) {
        let admin = login(backend, "admin", "bootstrap secret").await;
        assert_eq!(
            backend
                .create_user(
                    admin.login_id,
                    "alice".into(),
                    digest("old"),
                    "USER".into(),
                    true
                )
                .await
                .unwrap(),
            Mutation::Applied
        );
        let alice = login(backend, "alice", "old").await;
        (admin, alice)
    }

    #[tokio::test]
    async fn cancelled_socket_open_replies_release_capacity_before_periodic_reap() {
        let backend = open("sqlite::memory:").await;
        let admin = login(&backend, "admin", "bootstrap secret").await;
        tokio::time::pause();
        let now = Instant::now();
        let mut replies = Vec::new();
        for _ in 0..crate::delivery::MAX_USER_CONNECTIONS {
            let (reply, receiver) = oneshot::channel();
            backend
                .tx
                .send(Command::SocketOpen(admin.login_id, reply))
                .await
                .unwrap();
            replies.push(receiver);
        }
        // FIFO barrier: the owner has sent all replies, but open_socket's caller
        // has not resumed to turn any OpenedSocket into a SocketHandle/Lease.
        backend
            .request(|reply| Command::Snapshot("admin".into(), reply))
            .await
            .unwrap();
        assert!(replies.iter().all(|reply| !reply.is_empty()));
        assert!(backend.open_socket(admin.login_id).await.unwrap().is_none());
        drop(replies); // Cancellation after successful oneshot send.
        let socket = backend.open_socket(admin.login_id).await.unwrap();
        assert!(
            socket.is_some(),
            "cancelled replies still consume user slots"
        );
        assert_eq!(Instant::now(), now, "cleanup must not wait for a timer");
        drop(socket);
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn explicit_logout_scopes_revoke_before_reply_and_preserve_other_accounts() {
        for scope in [
            LogoutScope::CurrentUser,
            LogoutScope::User("alice".into()),
            LogoutScope::All,
        ] {
            let backend = open("sqlite::memory:").await;
            let (admin, alice) = create_alice(&backend).await;
            let second = login(&backend, "alice", "old").await;
            let socket = backend.open_socket(second.login_id).await.unwrap().unwrap();
            let (handle, _queue, closed) = socket.into_parts();
            let all = matches!(scope, LogoutScope::All);
            let actor = if matches!(scope, LogoutScope::CurrentUser) {
                alice.login_id
            } else {
                admin.login_id
            };
            assert!(matches!(
                backend.logout_sessions(actor, scope).await.unwrap(),
                LogoutResult::LoggedOut(_)
            ));
            assert!(*closed.borrow());
            assert!(!backend.connect_socket(&handle, false, None).await.unwrap());
            assert!(backend.get_user(&alice.login_id).await.unwrap().is_none());
            assert!(backend.get_user(&second.login_id).await.unwrap().is_none());
            assert_eq!(
                backend.get_user(&admin.login_id).await.unwrap().is_none(),
                all
            );
            assert_eq!(
                backend
                    .logout_sessions(alice.login_id, LogoutScope::CurrentUser)
                    .await
                    .unwrap(),
                LogoutResult::Unauthorized
            );
            assert_eq!(
                login(&backend, "alice", "old").await.account_id,
                alice.account_id
            );
            backend.shutdown().await.unwrap();
        }
    }

    #[tokio::test]
    async fn verified_old_password_finishing_after_change_cannot_register() {
        let backend = open("sqlite::memory:").await;
        let (_, alice) = create_alice(&backend).await;
        let (verified_tx, verified_rx) = oneshot::channel();
        let (resume_tx, resume_rx) = oneshot::channel();
        let slow = backend.clone();
        let task = tokio::spawn(async move {
            // This is the same verification/admission split as authenticate().
            let candidate = slow
                .verify_credentials(credentials("alice", "old"))
                .await
                .unwrap()
                .unwrap();
            verified_tx.send(()).unwrap();
            resume_rx.await.unwrap();
            slow.admit(candidate).await.unwrap()
        });
        verified_rx.await.unwrap();
        assert_eq!(
            backend
                .change_password(alice.login_id, None, digest("new"))
                .await
                .unwrap(),
            Mutation::Applied
        );
        resume_tx.send(()).unwrap();
        assert!(task.await.unwrap().is_none());
        assert!(backend.get_user(&alice.login_id).await.unwrap().is_none());
        assert!(
            backend
                .authenticate(credentials("alice", "old"))
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(login(&backend, "alice", "new").await.username, "alice");
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn registration_before_change_is_revoked_and_new_credentials_can_register() {
        let backend = open("sqlite::memory:").await;
        let (admin, alice) = create_alice(&backend).await;
        let second = login(&backend, "alice", "old").await;
        assert_eq!(
            backend
                .change_password(admin.login_id, Some("alice".into()), digest("new"))
                .await
                .unwrap(),
            Mutation::Applied
        );
        assert!(backend.get_user(&alice.login_id).await.unwrap().is_none());
        assert!(backend.get_user(&second.login_id).await.unwrap().is_none());
        assert!(backend.get_user(&admin.login_id).await.unwrap().is_some());
        let fresh = login(&backend, "alice", "new").await;
        assert_ne!(fresh.login_id, alice.login_id);
        assert_ne!(fresh.login_id, second.login_id);
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn logout_revokes_only_one_login_and_replayed_mutation_cannot_change_password() {
        let backend = open("sqlite::memory:").await;
        let (_, alice) = create_alice(&backend).await;
        let second = login(&backend, "alice", "old").await;
        // A request's middleware loaded User before logout, and its password
        // hashing completed only after the revoke barrier.
        let hash = backend.password_hash(digest("forbidden")).await.unwrap();
        backend.revoke_login(alice.login_id).await.unwrap();
        let result = backend
            .request(|reply| Command::Password {
                actor: alice.login_id,
                target: None,
                password_hash: hash,
                reply,
            })
            .await
            .unwrap();
        assert_eq!(result, Mutation::Unauthorized);
        assert!(backend.get_user(&second.login_id).await.unwrap().is_some());
        assert_eq!(login(&backend, "alice", "old").await.username, "alice");
        assert!(
            backend
                .authenticate(credentials("alice", "forbidden"))
                .await
                .unwrap()
                .is_none()
        );
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn deletion_blocks_late_authentication_and_revokes_all_target_logins() {
        let backend = open("sqlite::memory:").await;
        let (admin, alice) = create_alice(&backend).await;
        let second = login(&backend, "alice", "old").await;
        let delayed = backend
            .verify_credentials(credentials("alice", "old"))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            backend
                .delete_user(admin.login_id, "alice".into())
                .await
                .unwrap(),
            Mutation::Applied
        );
        assert!(backend.admit(delayed).await.unwrap().is_none());
        assert!(backend.get_user(&alice.login_id).await.unwrap().is_none());
        assert!(backend.get_user(&second.login_id).await.unwrap().is_none());
        assert!(backend.get_user(&admin.login_id).await.unwrap().is_some());
        assert_eq!(
            backend
                .create_user(
                    admin.login_id,
                    "alice".into(),
                    digest("new"),
                    "USER".into(),
                    true
                )
                .await
                .unwrap(),
            Mutation::Applied
        );
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn permissions_disabled_accounts_and_case_contract_are_enforced() {
        let backend = open("sqlite::memory:").await;
        let (admin, alice) = create_alice(&backend).await;
        assert_eq!(
            backend
                .change_password(alice.login_id, Some("admin".into()), digest("wrong"))
                .await
                .unwrap(),
            Mutation::Forbidden
        );
        assert_eq!(
            backend
                .delete_user(alice.login_id, "admin".into())
                .await
                .unwrap(),
            Mutation::Forbidden
        );
        assert_eq!(
            backend
                .delete_user(admin.login_id, "admin".into())
                .await
                .unwrap(),
            Mutation::AdminCannotBeDeleted
        );
        assert_eq!(
            backend
                .create_user(
                    admin.login_id,
                    "ALICE".into(),
                    digest("new"),
                    "USER".into(),
                    true
                )
                .await
                .unwrap(),
            Mutation::Invalid
        );
        assert!(
            backend
                .authenticate(credentials("ALICE", "old"))
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            backend
                .create_user(
                    admin.login_id,
                    "disabled".into(),
                    digest("new"),
                    "USER".into(),
                    false
                )
                .await
                .unwrap(),
            Mutation::Applied
        );
        assert!(
            backend
                .authenticate(credentials("disabled", "new"))
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            login(&backend, "admin", "bootstrap secret").await.role,
            Role::Admin
        );
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn unicode_name_reservations_match_java_uppercase_before_and_after_restart() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("users.sqlite").display());
        let pairs = [("Straße", "STRASSE"), ("σ", "ς")];
        let backend = open(&url).await;
        let admin = login(&backend, "admin", "bootstrap secret").await;
        for (original, variant) in pairs {
            assert_eq!(
                backend
                    .create_user(
                        admin.login_id,
                        original.into(),
                        digest("old"),
                        "USER".into(),
                        true
                    )
                    .await
                    .unwrap(),
                Mutation::Applied
            );
            assert_eq!(
                backend
                    .create_user(
                        admin.login_id,
                        variant.into(),
                        digest("new"),
                        "USER".into(),
                        true
                    )
                    .await
                    .unwrap(),
                Mutation::Invalid
            );
        }
        backend.shutdown().await.unwrap();

        let reopened = Backend::open(&url, None, TTL).await.unwrap();
        let admin = login(&reopened, "admin", "bootstrap secret").await;
        for (original, variant) in pairs {
            assert_eq!(login(&reopened, original, "old").await.username, original);
            assert_eq!(
                reopened
                    .create_user(
                        admin.login_id,
                        variant.into(),
                        digest("new"),
                        "USER".into(),
                        true
                    )
                    .await
                    .unwrap(),
                Mutation::Invalid
            );
            assert_eq!(
                reopened
                    .delete_user(admin.login_id, original.into())
                    .await
                    .unwrap(),
                Mutation::Applied
            );
            assert_eq!(
                reopened
                    .create_user(
                        admin.login_id,
                        variant.into(),
                        digest("new"),
                        "USER".into(),
                        true
                    )
                    .await
                    .unwrap(),
                Mutation::Applied
            );
        }
        reopened.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn sqlite_failure_does_not_revoke_or_replace_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("users.sqlite").display());
        let backend = open(&url).await;
        let (_, alice) = create_alice(&backend).await;
        let connection = SqlitePool::connect(&url).await.unwrap();
        sqlx::query("CREATE TRIGGER reject_password BEFORE UPDATE OF password_hash ON users BEGIN SELECT RAISE(ABORT, 'test failure'); END")
            .execute(&connection).await.unwrap();
        assert!(matches!(
            backend
                .change_password(alice.login_id, None, digest("new"))
                .await,
            Err(Error::Storage(_))
        ));
        assert!(backend.get_user(&alice.login_id).await.unwrap().is_some());
        assert_eq!(login(&backend, "alice", "old").await.username, "alice");
        assert!(
            backend
                .authenticate(credentials("alice", "new"))
                .await
                .unwrap()
                .is_none()
        );
        connection.close().await;
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn accepted_password_change_survives_cancelled_reply_and_is_durable() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("users.sqlite").display());
        let backend = open(&url).await;
        let (_, alice) = create_alice(&backend).await;
        let second = login(&backend, "alice", "old").await;
        let password_hash = backend.password_hash(digest("new")).await.unwrap();
        // Hold SQLite's writer lock so the mutation cannot commit before its
        // caller is cancelled. The no-op update leaves the account unchanged.
        let connection = SqlitePool::connect(&url).await.unwrap();
        let mut held = connection.begin().await.unwrap();
        sqlx::query("UPDATE users SET username=username WHERE username='alice'")
            .execute(&mut *held)
            .await
            .unwrap();
        let (reply, cancelled) = oneshot::channel();
        backend
            .tx
            .send(Command::Password {
                actor: alice.login_id,
                target: None,
                password_hash,
                reply,
            })
            .await
            .unwrap();
        // This is the cancellation boundary of Backend::request: admission to
        // the owner has completed, but the HTTP caller no longer awaits a reply.
        drop(cancelled);
        held.commit().await.unwrap();
        connection.close().await;
        // Current is queued after Password and acknowledges its completion.
        assert!(backend.get_user(&alice.login_id).await.unwrap().is_none());
        assert!(backend.get_user(&second.login_id).await.unwrap().is_none());
        backend.shutdown().await.unwrap();

        let reopened = Backend::open(&url, None, TTL).await.unwrap();
        assert!(
            reopened
                .authenticate(credentials("alice", "old"))
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            login(&reopened, "alice", "new").await.account_id,
            alice.account_id
        );
        reopened.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn durable_credentials_survive_restart_without_rebootstrapping() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("users.sqlite").display());
        let backend = open(&url).await;
        let (_, alice) = create_alice(&backend).await;
        assert_eq!(
            backend
                .change_password(alice.login_id, None, digest("new"))
                .await
                .unwrap(),
            Mutation::Applied
        );
        backend.shutdown().await.unwrap();
        let reopened = Backend::open(&url, None, TTL).await.unwrap();
        assert!(reopened.get_user(&alice.login_id).await.unwrap().is_none());
        assert!(
            reopened
                .authenticate(credentials("alice", "old"))
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            login(&reopened, "alice", "new").await.account_id,
            alice.account_id
        );
        assert_eq!(
            login(&reopened, "admin", "bootstrap secret").await.role,
            Role::Admin
        );
        reopened.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn bootstrap_rejects_names_changed_by_login_trim_without_creating_admin() {
        for username in ["\tadmin", "admin\0", "admin\r"] {
            let dir = tempfile::tempdir().unwrap();
            let url = format!("sqlite://{}", dir.path().join("users.sqlite").display());
            let result = Backend::open(
                &url,
                Some(Bootstrap {
                    username: username.into(),
                    password: "bootstrap secret".into(),
                }),
                TTL,
            )
            .await;
            if let Ok(backend) = &result {
                backend.shutdown().await.unwrap();
            }
            assert!(matches!(result, Err(Error::Bootstrap)), "{username:?}");
            // A rejected bootstrap must not install an inaccessible admin or
            // prevent the next valid bootstrap from populating the empty table.
            let backend = open(&url).await;
            assert_eq!(
                login(&backend, "admin", "bootstrap secret").await.role,
                Role::Admin
            );
            assert!(
                backend
                    .authenticate(credentials(username, "bootstrap secret"))
                    .await
                    .unwrap()
                    .is_none()
            );
            backend.shutdown().await.unwrap();
        }
    }

    fn account(id: u64, version: i64) -> Account {
        Account {
            id,
            username: format!("user{id}"),
            password_hash: "test representation".into(),
            role: Role::User,
            enabled: true,
            version,
        }
    }

    #[test]
    fn expiration_index_tracks_renew_revoke_and_due_entries_without_duplicates() {
        let mut registry = Registry::new(
            HashMap::from([(1, account(1, 0)), (2, account(2, 0))]),
            Duration::from_secs(60),
        );
        let now = Instant::now();
        let a = registry
            .admit(VerifiedAccount(account(1, 0)), now)
            .unwrap()
            .unwrap();
        let b = registry
            .admit(VerifiedAccount(account(2, 0)), now)
            .unwrap()
            .unwrap();
        for i in 1..100 {
            assert!(
                registry
                    .current_user(a.login_id, now + Duration::from_millis(i))
                    .is_some()
            );
            assert_eq!(registry.expirations.len(), registry.deadlines.len());
            assert_eq!(registry.expirations.len(), 2);
        }
        registry.expire(now + Duration::from_secs(60));
        assert!(!registry.core.logins()[b.login_id].valid);
        assert!(registry.core.logins()[a.login_id].valid);
        registry.revoke_account(1);
        assert!(registry.expirations.is_empty());
        assert!(registry.deadlines.is_empty());
    }

    #[test]
    fn inactivity_expiry_calls_core_revoke_and_touch_extends_deadline() {
        let now = Instant::now();
        let account = account(1, 0);
        let mut registry = Registry::new(HashMap::from([(1, account.clone())]), TTL);
        let first = registry
            .admit(VerifiedAccount(account.clone()), now)
            .unwrap()
            .unwrap();
        let second = registry
            .admit(VerifiedAccount(account), now)
            .unwrap()
            .unwrap();
        assert!(
            registry
                .current_user(first.login_id, now + Duration::from_secs(30))
                .is_some()
        );
        registry.expire(now + TTL);
        assert!(registry.core.logins()[first.login_id].valid);
        assert!(!registry.core.logins()[second.login_id].valid);
        registry.expire(now + Duration::from_secs(90));
        assert!(!registry.core.logins()[first.login_id].valid);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]
        #[test]
        fn credential_version_and_revoke_sequences_match_independent_model(commands in prop::collection::vec((0u8..5, 0usize..32), 1..100)) {
            let now = Instant::now();
            let original = account(1, 0);
            let mut registry = Registry::new(HashMap::from([(1, original)]), TTL);
            let mut epoch = 0;
            let mut candidates = Vec::new();
            let mut live = Vec::new();
            for (command, index) in commands {
                match command {
                    0 => {
                        candidates.push((registry.accounts[&1].clone(), epoch));
                    }
                    1 if !candidates.is_empty() => {
                        let (candidate, observed) = &candidates[index % candidates.len()];
                        let actual = registry.admit(VerifiedAccount(candidate.clone()), now).unwrap();
                        prop_assert_eq!(actual.is_some(), *observed == epoch);
                        if let Some(user) = actual {
                            prop_assert_eq!(user.login_id, live.len());
                            live.push(true);
                        }
                    }
                    2 => {
                        epoch += 1;
                        registry.replace_password(1, format!("hash{epoch}"), epoch);
                        live.fill(false);
                    }
                    3 if !live.is_empty() => {
                        let id = index % live.len();
                        registry.revoke(id);
                        live[id] = false;
                    }
                    _ => {}
                }
                prop_assert_eq!(registry.core.logins().len(), live.len());
                for (id, expected) in live.iter().enumerate() {
                    prop_assert_eq!(registry.current_user(id, now).is_some(), *expected);
                    prop_assert_eq!(registry.core.logins()[id].valid, *expected);
                }
            }
        }
    }
    include!("account_lifecycle_tests.rs");
    include!("account_session_tests.rs");
    include!("auth_lockout_tests.rs");
}

#[cfg(test)]
mod p2p_upgrade_tests {
    use super::*;
    use crate::p2p_network::Settings;
    use clipcascade_rs::p2p::Limits;

    #[tokio::test]
    async fn dropped_successful_open_reply_releases_p2p_capacity_immediately() {
        let backend = Backend::open_with_persistence(
            "sqlite::memory:",
            Some(Bootstrap {
                username: "admin".into(),
                password: "secret".into(),
            }),
            Duration::from_secs(3600),
            false,
        )
        .await
        .unwrap();
        let user = backend
            .authenticate(Credentials {
                client_ip: "127.0.0.1".parse().unwrap(),
                username: "admin".into(),
                password: hex::encode(Sha3_512::digest(b"secret")),
            })
            .await
            .unwrap()
            .unwrap();
        let settings = Settings {
            limits: Limits {
                global: Some(1),
                per_user: Some(1),
            },
            ..Settings::default()
        };
        let (reply, pending) = oneshot::channel();
        backend
            .tx
            .send(Command::P2pOpen(user.login_id, settings.clone(), reply))
            .await
            .unwrap();
        // FIFO owner acknowledgement proves the Socket is in the unconsumed reply.
        backend
            .request(|reply| Command::Snapshot("admin".into(), reply))
            .await
            .unwrap();
        assert!(
            backend
                .open_p2p(user.login_id, settings.clone())
                .await
                .unwrap()
                .is_none()
        );
        drop(pending);
        let socket = backend
            .open_p2p(user.login_id, settings)
            .await
            .unwrap()
            .unwrap();
        drop(socket);
        backend.shutdown().await.unwrap();
    }
}
