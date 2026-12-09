//! Library storage with a narrow invalid-record boundary, not a session framework.
use async_trait::async_trait;
use tower_sessions::{
    SessionStore,
    session::{Id, Record},
    session_store::{self, ExpiredDeletion},
};
use tower_sessions_moka_store::MokaStore;
use tower_sessions_sqlx_store::SqliteStore;

#[derive(Clone, Debug)]
pub enum Store {
    Memory(MokaStore),
    Sql(SqliteStore),
}

impl Store {
    pub async fn cleanup(&self) -> session_store::Result<()> {
        if let Self::Sql(store) = self {
            store.delete_expired().await?;
        }
        Ok(())
    }
}

#[async_trait]
impl SessionStore for Store {
    async fn create(&self, record: &mut Record) -> session_store::Result<()> {
        match self {
            Self::Memory(store) => store.create(record).await,
            Self::Sql(store) => {
                let mut encoded = encode(record)?;
                store.create(&mut encoded).await?;
                record.id = encoded.id;
                Ok(())
            }
        }
    }

    async fn save(&self, record: &Record) -> session_store::Result<()> {
        match self {
            Self::Memory(store) => store.save(record).await,
            Self::Sql(store) => store.save(&encode(record)?).await,
        }
    }

    async fn load(&self, id: &Id) -> session_store::Result<Option<Record>> {
        let loaded = match self {
            Self::Memory(store) => store.load(id).await,
            Self::Sql(store) => store
                .load(id)
                .await
                .and_then(|record| record.map(decode).transpose()),
        };
        match loaded {
            // Corrupt records are invalid credentials, not server errors. Actual
            // database failures remain errors and never fall back to a cache.
            Err(session_store::Error::Decode(_)) => {
                self.delete(id).await?;
                Ok(None)
            }
            Ok(Some(record))
                if record.id != *id
                    || record.expiry_date <= time::OffsetDateTime::now_utc()
                    || !valid_auth_data(&record) =>
            {
                self.delete(id).await?;
                Ok(None)
            }
            other => other,
        }
    }

    async fn delete(&self, id: &Id) -> session_store::Result<()> {
        match self {
            Self::Memory(store) => store.delete(id).await,
            Self::Sql(store) => store.delete(id).await,
        }
    }
}

fn valid_auth_data(record: &Record) -> bool {
    #[derive(serde::Deserialize)]
    struct AuthData {
        #[serde(rename = "user_id")]
        _user_id: Option<String>,
        #[serde(rename = "auth_hash")]
        _auth_hash: Option<Vec<u8>>,
    }
    record
        .data
        .get("axum-login.data")
        .is_none_or(|data| serde_json::from_value::<AuthData>(data.clone()).is_ok())
        && record
            .data
            .get("clipcascade.authenticated")
            .is_none_or(serde_json::Value::is_boolean)
        && record
            .data
            .get("csrf_token")
            .is_none_or(serde_json::Value::is_string)
}

// serde_json's arbitrary_precision Number serialization is not MessagePack
// compatible (even auth_hash bytes become ["36"] instead of 36). Keep the
// application's exact JSON inside a string; the library still owns Record/SQL.
const JSON_DATA: &str = "clipcascade.json.v1";

fn encode(record: &Record) -> session_store::Result<Record> {
    let mut encoded = record.clone();
    encoded.data = std::collections::HashMap::from([(
        JSON_DATA.into(),
        serde_json::Value::String(
            serde_json::to_string(&record.data)
                .map_err(|error| session_store::Error::Encode(error.to_string()))?,
        ),
    )]);
    Ok(encoded)
}

fn decode(mut record: Record) -> session_store::Result<Record> {
    let json = record
        .data
        .get(JSON_DATA)
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| session_store::Error::Decode("missing JSON session envelope".into()))?;
    record.data = serde_json::from_str(json)
        .map_err(|error| session_store::Error::Decode(error.to_string()))?;
    Ok(record)
}
