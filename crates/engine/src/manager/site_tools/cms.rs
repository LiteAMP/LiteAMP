//! Retarget the literal settings written by our installers without loading
//! wp-config.php, configuration.php, plugins or other code from the project.
use super::*;
use crate::{Credentials, TemplateId};

mod ports;

/// Prepare all affected files before changing any project or workspace settings.
/// An existing-folder project has no trusted template marker and is never edited.
pub(crate) fn prepare_port_change(
    project: &Project,
    port: u16,
) -> Result<Option<PortChange>, String> {
    prepare_at(project, Path::new(&project.root), port)
}

/// A recovery operation must still allow a custom site to be recovered.
/// If ownership cannot be verified, leave the file intact and tell the user
/// how to check it. A failed write to a verified file remains a hard error.
pub(in crate::manager) fn prepare_recovery(
    project: &Project,
    root: &Path,
    port: u16,
    warning: &mut Option<String>,
) -> Option<PortChange> {
    prepare_at(project, root, port).unwrap_or_else(|_| {
        *warning = Some(format!(
            "LiteAMP could not verify the site's database connection. Compare the CMS settings with Databases → Connection before using the site. The local {} port is {port}.",
            project.mysql_name()
        ));
        None
    })
}

fn prepare_at(project: &Project, root: &Path, port: u16) -> Result<Option<PortChange>, String> {
    let (name, wp) = match project.template {
        Some(TemplateId::Joomla) => ("configuration.php", false),
        Some(TemplateId::Wordpress) => ("wp-config.php", true),
        _ => return Ok(None),
    };
    let path = root.join(name);
    let db = vault::existing_mysql(&project.id, port)?;
    PortChange::prepare(path, wp, &db)
}

// Contains the original credentials. Keep it in memory only and out of logs.
pub(crate) struct PortChange {
    path: PathBuf,
    original: String,
    updated: String,
}

const CUSTOM:&str="The CMS configuration is customized or the original database is missing. Restore the standard LiteAMP connection settings before cloning.";
fn quoted(value: &str) -> String {
    format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"))
}
fn connection(db: &Credentials) -> [(&'static str, String); 4] {
    [
        ("DB_NAME", db.database.clone()),
        ("DB_USER", db.user.clone()),
        ("DB_PASSWORD", db.password.clone()),
        ("DB_HOST", format!("127.0.0.1:{}", db.port)),
    ]
}

fn wordpress(
    text: &str,
    source: &Credentials,
    target: &Credentials,
    url: &str,
) -> Result<String, String> {
    let mut config = text.to_owned();
    for ((field, old), (_, new)) in connection(source).into_iter().zip(connection(target)) {
        let define = |val: &str| format!("define('{field}', {});", quoted(val));
        if config.lines().filter(|line| *line == define(&old)).count() != 1 {
            return Err(CUSTOM.into());
        }
        config = config.replace(&define(&old), &define(&new));
    }
    let mut output = String::new();
    let mut changed = false;
    for line in config.lines() {
        if line.starts_with("$liteampUrl = '") {
            output.push_str(&format!("$liteampUrl = {};", quoted(url)));
            changed = true;
        } else if ["AUTH", "SECURE_AUTH", "LOGGED_IN", "NONCE"]
            .iter()
            .any(|purpose| {
                ["KEY", "SALT"]
                    .iter()
                    .any(|suffix| line.starts_with(&format!("define('{purpose}_{suffix}', '")))
            })
        {
            let (field, _) = line.split_once(',').ok_or(CUSTOM)?;
            output.push_str(&format!("{field}, '{}{}');", key(), key()));
        } else {
            output.push_str(line);
        }
        output.push('\n');
    }
    if !changed || !config.contains("$table_prefix = 'wp_';") {
        return Err(CUSTOM.into());
    }
    Ok(output)
}

fn joomla(
    text: &str,
    source: &Credentials,
    target: &Credentials,
    p: &Project,
) -> Result<String, String> {
    let mut config = text.to_owned();
    let mut fields = Vec::new();
    for ((field, (_, old)), (_, new)) in ["db", "user", "password", "host"]
        .into_iter()
        .zip(connection(source))
        .zip(connection(target))
    {
        fields.push((field, Some(old), new));
    }
    let root = Path::new(&p.root);
    fields.extend([
        (
            "log_path",
            None,
            root.join("administrator/logs").display().to_string(),
        ),
        ("tmp_path", None, root.join("tmp").display().to_string()),
        ("smtpport", None, p.mail_port.to_string()),
        ("secret", None, key()),
        ("live_site", None, String::new()),
    ]);
    for (field, expected, value) in fields {
        let prefix = format!("public ${field} = ");
        let mut lines = config
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with(&prefix));
        let line = lines.next().ok_or(CUSTOM)?;
        if lines.next().is_some() || !line.ends_with(';') {
            return Err(CUSTOM.into());
        }
        if let Some(old) = expected {
            if line != format!("{prefix}{};", quoted(&old)) && line != format!("{prefix}\"{old}\";")
            {
                return Err(CUSTOM.into());
            }
        }
        config = config.replacen(line, &format!("{prefix}{};", quoted(&value)), 1);
    }
    Ok(config)
}

pub(super) fn configure(
    w: &mut Manager,
    p: &Project,
    source: Option<&Credentials>,
) -> Result<(), String> {
    let root = Path::new(&p.root);
    let wp = match p.template {
        Some(TemplateId::Wordpress) => true,
        Some(TemplateId::Joomla) => false,
        _ => return Ok(()),
    };
    let file = root.join(if wp {
        "wp-config.php"
    } else {
        "configuration.php"
    });
    if files::plain(&file)?.len() > 1024 * 1024 {
        return Err(CUSTOM.into());
    }
    let text = fs::read_to_string(&file).map_err(err)?;
    let source = source.ok_or(CUSTOM)?;
    let target = w.credentials(MYSQL)?;
    let result = if wp {
        let address = p.address();
        let url = address.trim_end_matches('/');
        let config = wordpress(&text, source, &target, url)?;
        // Project hostnames have been restricted to validated DNS labels.
        w.db_query(MYSQL,&format!("UPDATE wp_options SET option_value = '{url}' WHERE option_name IN ('home','siteurl')"))?;
        config
    } else {
        joomla(&text, source, &target, p)?
    };
    #[cfg(windows)]
    if file.metadata().map_err(err)?.permissions().readonly() {
        let mut permissions = file.metadata().map_err(err)?.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        fs::set_permissions(&file, permissions).map_err(err)?;
    }
    write_atomic(&file, result.as_bytes())
}
