//! Opt-in discovery reads directory metadata only. Never start services,
//! execute code, provision databases or modify a site's source files here.
use crate::{config::PortProbe, Manager, Project};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Component, Path, PathBuf},
};
use uuid::Uuid;

const MAX_ENTRIES: usize = 512;
const MAX_CANDIDATES: usize = 64;
const CHANGED: &str = "The folders or project settings changed. Scan again and review the sites.";

#[derive(Serialize)]
pub struct Discovery {
    pub root: String,
    pub candidates: Vec<DiscoveredProject>,
    pub truncated: bool,
}

#[derive(Serialize)]
pub struct DiscoveredProject {
    pub project: Project,
    pub kind: &'static str,
}

/// A background scan can release the workspace lock before touching the disk.
pub struct DiscoveryScan {
    home: PathBuf,
    root: String,
    projects: Vec<Project>,
    mysql: u16,
    postgres: u16,
}

impl Manager {
    pub fn discovery_root(&self) -> &str {
        &self.cfg.discovery_root
    }

    pub fn discovery_scan(&self) -> DiscoveryScan {
        let cfg = &self.cfg;
        DiscoveryScan {
            home: self.home.clone(),
            root: cfg.discovery_root.clone(),
            projects: cfg.projects.iter().chain(&cfg.archived).cloned().collect(),
            mysql: cfg.settings.mysql_port,
            postgres: cfg.settings.postgres_port,
        }
    }

    pub fn set_discovery_root(&mut self, root: String) -> Result<Discovery, String> {
        let mut scan = self.discovery_scan();
        scan.root = root;
        let result = scan.scan()?;
        if result.root != self.cfg.discovery_root {
            let mut cfg = self.cfg.clone();
            cfg.discovery_root.clone_from(&result.root);
            self.commit(cfg)?;
        }
        Ok(result)
    }

    pub fn import_projects(&mut self, projects: Vec<Project>) -> Result<(), String> {
        if projects.is_empty() || projects.len() > MAX_CANDIDATES {
            return Err("Select one or more sites from the current scan.".into());
        }
        // Match every proposed field against a fresh scan, including the
        // document root and URL the user reviewed. Only store engine proposals.
        let mut found: HashMap<_, _> = self
            .discovery_scan()
            .scan()?
            .candidates
            .into_iter()
            .map(|c| (c.project.root.clone(), c.project))
            .collect();
        let mut cfg = self.cfg.clone();
        for selected in projects {
            let mut project = found.remove(&selected.root).ok_or(CHANGED)?;
            if project != selected {
                return Err(CHANGED.into());
            }
            self.check_root(&project)?;
            project.id = Uuid::new_v4().simple().to_string();
            cfg.projects.push(project);
        }
        self.commit(cfg)
    }
}

fn plain(path: &Path, dir: bool) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Junctions and cloud placeholders are also reparse points.
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    if dir {
        meta.is_dir()
    } else {
        meta.is_file()
    }
}

fn parent_folder(root: &str, home: &Path) -> Result<PathBuf, String> {
    const INVALID: &str = "Choose an existing local folder without symbolic links or junctions.";
    let path = Path::new(root);
    if !path.is_absolute() || path.parent().is_none() {
        return Err(INVALID.into());
    }
    #[cfg(windows)]
    if !matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)))
    {
        return Err(INVALID.into());
    }
    crate::web::path(path)?;
    // Inspect ancestors from the volume down, so an intermediate link does
    // not turn a future automatic scan into a scan of an unrelated location.
    let mut folder = PathBuf::new();
    for component in path.components() {
        folder.push(component);
        if component == Component::ParentDir
            || (matches!(component, Component::Normal(_)) && !plain(&folder, true))
        {
            return Err(INVALID.into());
        }
    }
    let resolved = folder.canonicalize().map_err(|_| INVALID)?;
    if resolved.parent().is_none() || resolved.starts_with(home) {
        return Err("Choose a sites folder outside LiteAMP's private workspace.".into());
    }
    Ok(resolved)
}

fn site(folder: &Path) -> Option<(PathBuf, &'static str)> {
    // Prefer a public document root even if the repository also has a front
    // controller in its top-level directory. Never search arbitrary subtrees.
    for sub in ["public", "web", "htdocs", "public_html", ""] {
        let root = if sub.is_empty() {
            folder.to_owned()
        } else {
            folder.join(sub)
        };
        if !plain(&root, true) {
            continue;
        }
        if plain(&root.join("index.php"), false) {
            let kind =
                if plain(&root.join("wp-includes"), true) && plain(&root.join("wp-admin"), true) {
                    "WordPress"
                } else if plain(&root.join("administrator"), true)
                    && (plain(&root.join("configuration.php"), false)
                        || plain(&root.join("libraries"), true))
                {
                    "Joomla"
                } else {
                    "PHP"
                };
            return Some((root, kind));
        }
        if plain(&root.join("index.html"), false) {
            return Some((root, "Static"));
        }
    }
    None
}

#[derive(Default)]
pub(crate) struct ProjectPorts {
    used: HashSet<u16>,
    probe: PortProbe,
}

impl ProjectPorts {
    pub(crate) fn reserve(&mut self, project: &Project, mysql: u16, postgres: u16) {
        self.used.extend([
            project.port,
            project.https_port,
            project.mail_port,
            project.mysql_port.unwrap_or(mysql),
            project.postgres_port.unwrap_or(postgres),
        ]);
    }

    pub(crate) fn claim(&mut self, start: u16, check_live: bool) -> Result<u16, String> {
        (start..=u16::MAX)
            .chain(1024..start)
            .filter(|port| self.used.insert(*port))
            .take(256)
            .find(|&port| !check_live || self.probe.free(port))
            .ok_or_else(|| "No free project port found. Try a smaller sites folder.".into())
    }
}

#[derive(Default)]
struct Reservations {
    ports: ProjectPorts,
    names: HashSet<String>,
    hosts: HashSet<String>,
}

fn label(name: &str) -> String {
    let slug = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_ascii_lowercase();
    if slug.is_empty() {
        "project".into()
    } else {
        slug
    }
}

impl DiscoveryScan {
    fn propose(
        &self,
        name: &str,
        root: &Path,
        reserved: &mut Reservations,
    ) -> Result<Project, String> {
        // Only HTTP is enabled on import.
        let ports = &mut reserved.ports;
        let mysql = ports.claim(self.mysql, false)?;
        let postgres = ports.claim(self.postgres, false)?;
        let mut project = Project {
            id: String::new(),
            name: String::new(),
            host: String::new(),
            root: root.to_string_lossy().into_owned(),
            port: ports.claim(8080, true)?,
            https: false,
            https_port: ports.claim(8443, false)?,
            mail: false,
            mail_port: ports.claim(1025, false)?,
            mysql: false,
            mariadb: false,
            postgresql: false,
            mysql_port: (mysql != self.mysql).then_some(mysql),
            postgres_port: (postgres != self.postgres).then_some(postgres),
            php_runtime: None,
            template: None,
            admin_user: String::new(),
            pinned: false,
            wildcard: false,
            aliases: Vec::new(),
            rewrite: Default::default(),
        };
        let base = label(name);
        // Proposals have exactly one label before ".localhost", so only
        // exact hostnames and aliases can conflict with a proposed domain.
        for number in 1..=reserved.names.len() + reserved.hosts.len() + 1 {
            let suffix = if number == 1 {
                String::new()
            } else {
                format!("-{number}")
            };
            let title: String = name.chars().take(90 - suffix.len()).collect();
            project.name = format!("{}{suffix}", title.trim_end());
            let slug = &base[..base.len().min(63 - suffix.len())];
            project.host = format!("{}{suffix}.localhost", slug.trim_end_matches('-'));
            let folded = project.name.to_lowercase();
            if !reserved.names.contains(&folded) && !reserved.hosts.contains(&project.host) {
                project.validate_hosts()?;
                reserved.names.insert(folded);
                reserved.hosts.insert(project.host.clone());
                return Ok(project);
            }
        }
        Err("Cannot find a unique project name. Add this folder manually.".into())
    }

    pub fn scan(mut self) -> Result<Discovery, String> {
        let mut result = Discovery {
            root: std::mem::take(&mut self.root),
            candidates: vec![],
            truncated: false,
        };
        if result.root.is_empty() {
            return Ok(result);
        }
        let home = self.home.canonicalize().map_err(|e| e.to_string())?;
        let folder = parent_folder(&result.root, &home)?;
        let mut children = Vec::new();
        let entries =
            fs::read_dir(&folder).map_err(|e| format!("Cannot scan this sites folder. {e}"))?;
        for (index, entry) in entries.enumerate() {
            if index >= MAX_ENTRIES {
                result.truncated = true;
                break;
            }
            let Ok(entry) = entry else { continue };
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if !name.trim().is_empty()
                && !name.starts_with('.')
                && !matches!(
                    name.to_ascii_lowercase().as_str(),
                    "vendor" | "node_modules"
                )
                && !name.chars().any(char::is_control)
                && crate::web::path(&entry.path()).is_ok()
            {
                children.push(name);
            }
        }
        children.sort();
        let mut reserved = Reservations::default();
        let mut known = HashSet::new();
        for project in &self.projects {
            reserved.ports.reserve(project, self.mysql, self.postgres);
            reserved.names.insert(project.name.to_lowercase());
            reserved
                .hosts
                .extend(project.exact_hosts().map(str::to_owned));
            if let Ok(path) = fs::canonicalize(&project.root) {
                known.insert(path);
            }
        }
        for name in children {
            let child = folder.join(&name);
            if home.starts_with(&child) || known.contains(&child) || !plain(&child, true) {
                continue;
            }
            let Some((root, kind)) = site(&child) else {
                continue;
            };
            // Compare resolved paths. On case-insensitive volumes the
            // detected "public" folder may actually be named "Public".
            let Ok(root) = root.canonicalize() else {
                continue;
            };
            if !root.starts_with(&child) || !known.insert(root.clone()) {
                continue;
            }
            if result.candidates.len() >= MAX_CANDIDATES {
                result.truncated = true;
                break;
            }
            // Retain the chosen spelling for display (no verbatim Windows
            // prefix), using only paths that were inspected above.
            let path =
                Path::new(&result.root).join(root.strip_prefix(&folder).map_err(|_| CHANGED)?);
            let project = self.propose(name.trim(), &path, &mut reserved)?;
            result.candidates.push(DiscoveredProject { project, kind });
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests;
