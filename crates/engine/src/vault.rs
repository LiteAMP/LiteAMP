use crate::db::Engine;
use keyring::{Entry, Error};
use serde::Serialize;
use std::path::Path;
use uuid::Uuid;

#[derive(Serialize)]
pub struct Credentials {
    pub user: String,
    pub database: String,
    pub password: String,
    pub port: u16,
    pub host: &'static str,
}

pub(crate) struct Access {
    pub project: Credentials,
    pub admin: String,
}

pub(crate) fn entry(id: &str, engine: Engine) -> Result<Entry, String> {
    Entry::new("dev.liteamp.desktop", &format!("{id}-{engine:?}"))
        .map_err(|e| format!("Cannot open the system credential store. {e}"))
}

fn random() -> String {
    Uuid::new_v4().simple().to_string()
}

// Editing a CMS port must never initialize or replace a missing credential.
pub(crate) fn existing_mysql(id: &str, port: u16) -> Result<Credentials, String> {
    let secret = entry(id, Engine::MySql)?.get_password().map_err(|e| match e {
        Error::NoEntry => "Restore the original database credentials in the system credential store before updating the CMS connection.",
        _ => "Unlock the system credential store before updating the CMS connection.",
    })?;
    Ok(decode(id, port, &secret)?.project)
}

pub(crate) fn access(id: &str, engine: Engine, port: u16, work: &Path) -> Result<Access, String> {
    let item = entry(id, engine)?;
    let secret=match item.get_password(){
        Ok(secret)=>secret,
        Err(Error::NoEntry) if !work.join("data").try_exists().map_err(|e|e.to_string())?=>{
            let secret=format!("{}:{}",random(),random());
            item.set_password(&secret).map_err(|e|format!("Cannot save database credentials. Unlock the system credential store and try again. {e}"))?;
            if item.get_password().ok().as_deref()!=Some(secret.as_str()){
                return Err("Could not verify the stored credentials. Unlock your system credential store and retry.".into())
            }
            secret
        }
        Err(Error::NoEntry)=>return Err("The original database credentials are missing. Restore them in the system credential store before starting this database.".into()),
        Err(e)=>return Err(format!("Unlock your system credential store and try again. {e}"))
    };
    decode(id, port, &secret)
}

fn decode(id: &str, port: u16, secret: &str) -> Result<Access, String> {
    let (password, admin) = secret
        .split_once(':')
        .filter(|(password, admin)| !password.is_empty() && !admin.is_empty())
        .ok_or("Stored credentials are incomplete.")?;
    Ok(Access {
        project: Credentials {
            user: "liteamp".into(),
            database: format!("liteamp_{}", &id[..12]),
            password: password.into(),
            port,
            host: "127.0.0.1",
        },
        admin: admin.into(),
    })
}
