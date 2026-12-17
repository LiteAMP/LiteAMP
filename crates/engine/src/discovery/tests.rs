use super::*;

fn workspace() -> (tempfile::TempDir, Manager, PathBuf) {
    let scratch = tempfile::tempdir().unwrap();
    let base = scratch.path().canonicalize().unwrap();
    #[cfg(windows)]
    let base = PathBuf::from(text(&base).trim_start_matches(r"\\?\"));
    let w = Manager::open(base.join("private")).unwrap();
    let sites = base.join("Sites");
    fs::create_dir(&sites).unwrap();
    (scratch, w, sites)
}

fn file(root: &Path, name: &str) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, b"untrusted").unwrap();
}

fn text(path: &Path) -> String {
    path.to_str().unwrap().to_string()
}

#[test]
fn discovery_is_opt_in_shallow_and_prefers_public_roots() {
    let (_temp, mut w, sites) = workspace();
    for path in [
        ".cache/index.php",
        "node_modules/index.php",
        "vendor/index.php",
        "nested/deep/index.php",
        "source/composer.json",
        "unsafe[name]/index.php",
        "Books/index.php",
        "Books/public/index.php",
        "Catalog/htdocs/index.html",
        "Docs/public_html/index.php",
        "Forum/index.php",
        "Forum/administrator/index.php",
        "Forum/configuration.php",
        "Journal/web/index.php",
        "Shop/index.php",
        "Shop/wp-admin/index.php",
        "Shop/wp-includes/version.php",
    ] {
        file(&sites, path);
    }
    assert!(w.discovery_root().is_empty());
    assert!(w.discovery_scan().scan().unwrap().candidates.is_empty());
    let scan = w.set_discovery_root(text(&sites)).unwrap();
    assert_eq!(scan.root, text(&sites));
    assert!(!scan.truncated);
    let items: Vec<_> = scan
        .candidates
        .iter()
        .map(|c| (c.project.name.as_str(), c.kind))
        .collect();
    assert_eq!(
        items,
        [
            ("Books", "PHP"),
            ("Catalog", "Static"),
            ("Docs", "PHP"),
            ("Forum", "Joomla"),
            ("Journal", "PHP"),
            ("Shop", "WordPress")
        ]
    );
    assert_eq!(
        Path::new(&scan.candidates[0].project.root),
        sites.join("Books/public")
    );
    for c in &scan.candidates {
        let p = &c.project;
        assert!(!p.mysql && !p.postgresql && !p.mail && !p.https && !p.pinned);
        assert!(p.template.is_none() && p.admin_user.is_empty() && p.id.is_empty());
        let json = serde_json::to_value(c).unwrap();
        assert_eq!(
            serde_json::from_value::<Project>(json["project"].clone()).unwrap(),
            *p
        );
    }
    assert_eq!(w.snapshot().projects.len(), 1);
    let home = w.home.clone();
    drop(w);
    let mut w = Manager::open(home).unwrap();
    assert_eq!(w.discovery_root(), text(&sites));
    assert_eq!(w.discovery_scan().scan().unwrap().candidates.len(), 6);
    assert!(w.set_discovery_root(String::new()).unwrap().root.is_empty());
    assert!(w.discovery_scan().scan().unwrap().candidates.is_empty());
}

#[test]
fn import_reserves_unique_names_domains_and_ports_without_changing_selection() {
    let (_temp, mut w, sites) = workspace();
    let mut original = w.cfg.current().clone();
    original.aliases.push("shop.localhost".into());
    original.wildcard = true;
    w.save_project(original.clone()).unwrap();
    for name in ["Shop", "Shop!", "welcome", "東京", "a very long part of a name that should exceed a total of ninety characters without clipping the suffix", "Another"] {
        file(&sites, &format!("{name}/index.php"));
    }
    let scan = w.set_discovery_root(text(&sites)).unwrap();
    assert_eq!(scan.candidates.len(), 6);
    let mut used = HashSet::new();
    for p in std::iter::once(&original).chain(scan.candidates.iter().map(|c| &c.project)) {
        let settings = p.settings(&w.cfg.settings);
        for port in [
            p.port,
            p.https_port,
            p.mail_port,
            settings.mysql_port,
            settings.postgres_port,
        ] {
            assert!(used.insert(port));
        }
        assert!(crate::config::valid_domain(&p.host));
        assert_ne!(p.host, "shop.localhost");
        assert!(p.name.chars().count() <= 90);
    }
    let mut selected: Vec<_> = scan.candidates.into_iter().map(|c| c.project).collect();
    let first = selected.remove(0);
    w.import_projects(selected).unwrap();
    let remaining = w.discovery_scan().scan().unwrap().candidates;
    assert_eq!(remaining.len(), 1);
    assert_eq!(first.root, remaining[0].project.root);
    w.import_projects(vec![remaining[0].project.clone()])
        .unwrap();
    assert!(w.discovery_scan().scan().unwrap().candidates.is_empty());
    assert_eq!(w.cfg.current(), &original);
    assert_eq!(w.cfg.projects.len(), 7);
    assert!(w.snapshot().running_projects.is_empty());
    let id = w.cfg.projects[1].id.clone();
    w.remove(id).unwrap();
    assert!(w.discovery_scan().scan().unwrap().candidates.is_empty());
    assert_eq!(
        fs::read(sites.join("Shop/index.php")).unwrap(),
        b"untrusted"
    );
    let home = w.home.clone();
    drop(w);
    let w = Manager::open(home).unwrap();
    assert_eq!(w.cfg.projects.len(), 6);
    assert_eq!(w.cfg.current(), &original);
    assert_eq!(w.cfg.archived.len(), 1);
}

#[test]
fn import_rechecks_every_selection_and_commits_only_a_complete_batch() {
    let (_temp, mut w, sites) = workspace();
    file(&sites, "a/index.php");
    file(&sites, "b/index.php");
    let proposals = w.set_discovery_root(text(&sites)).unwrap().candidates;
    let a = proposals[0].project.clone();
    let b = proposals[1].project.clone();
    let path = w.home.join("projects.json");
    let before = fs::read(&path).unwrap();
    assert!(w.import_projects(vec![]).is_err());
    assert!(w.import_projects(vec![a.clone(), a.clone()]).is_err());
    let mut tampered = b.clone();
    tampered.mysql = true;
    assert!(w.import_projects(vec![a.clone(), tampered]).is_err());
    let mut injected = b.clone();
    injected.root = text(&w.home);
    assert!(w.import_projects(vec![a.clone(), injected]).is_err());
    file(&sites, "b/public/index.php");
    assert!(w.import_projects(vec![a, b]).is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(w.cfg.projects.len(), 1);
}

#[test]
fn invalid_roots_leave_the_last_preference_intact_and_missing_roots_can_be_disabled() {
    let (_temp, mut w, sites) = workspace();
    w.set_discovery_root(text(&sites)).unwrap();
    for root in [
        &w.home.clone(),
        &sites.join("missing"),
        &sites.join("../Sites"),
        Path::new("relative"),
    ] {
        assert!(w.set_discovery_root(text(root)).is_err(), "{root:?}");
        assert_eq!(w.discovery_root(), text(&sites));
    }
    fs::remove_dir(&sites).unwrap();
    assert!(w.discovery_scan().scan().is_err());
    assert!(w.set_discovery_root(String::new()).is_ok());
}

#[test]
fn limits_large_folders_and_lists_new_children_after_import() {
    let (_temp, mut w, sites) = workspace();
    for i in 0..=MAX_CANDIDATES {
        file(&sites, &format!("site-{i}/index.php"));
    }
    let batch = w.set_discovery_root(text(&sites)).unwrap();
    assert!(batch.truncated);
    assert_eq!(batch.candidates.len(), MAX_CANDIDATES);
    w.import_projects(batch.candidates.into_iter().map(|c| c.project).collect())
        .unwrap();
    let last = w.discovery_scan().scan().unwrap();
    assert!(!last.truncated);
    assert_eq!(last.candidates.len(), 1);
}

#[cfg(windows)]
#[test]
fn mixed_case_document_root_is_only_added_once() {
    let (_temp, mut w, sites) = workspace();
    file(&sites, "Blog/Public/index.php");
    let mut found = w.set_discovery_root(text(&sites)).unwrap();
    let p = found.candidates.remove(0).project;
    assert_eq!(p.root, text(&sites.join("Blog").join("Public")));
    w.import_projects(vec![p]).unwrap();
    assert!(w.discovery_scan().scan().unwrap().candidates.is_empty());
}

#[cfg(unix)]
#[test]
fn rejects_linked_parents_children_document_roots_and_entry_files() {
    use std::os::unix::fs::symlink;
    let (_temp, mut w, sites) = workspace();
    let other = sites.with_file_name("outside");
    file(&other, "index.php");
    symlink(&other, sites.join("child")).unwrap();
    fs::create_dir(sites.join("folder")).unwrap();
    symlink(&other, sites.join("folder/public")).unwrap();
    fs::create_dir(sites.join("page")).unwrap();
    symlink(other.join("index.php"), sites.join("page/index.php")).unwrap();
    assert!(w
        .set_discovery_root(text(&sites))
        .unwrap()
        .candidates
        .is_empty());
    let link = sites.with_file_name("link");
    symlink(&sites, &link).unwrap();
    assert!(w.set_discovery_root(text(&link)).is_err());
    assert!(w.set_discovery_root(text(&link.join("folder"))).is_err());
}
