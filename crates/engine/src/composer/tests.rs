use super::*;
use std::fs;

#[test]
fn legacy_composer_support_follows_the_managed_release_minimum() {
    let modules = ["phar", "json", "openssl", "filter", "hash", "iconv"]
        .map(str::to_owned)
        .into_iter()
        .collect();
    for version in ["5.6.40", "7.0.33", "7.1.33", "7.2.4"] {
        assert!(requirements(version, &modules).unwrap().contains("7.2.5"));
    }
    for version in ["7.2.5", "7.4.33", "8.5.13"] {
        assert!(requirements(version, &modules).is_none());
    }
}

#[test]
fn command_line_parses_constraints_and_paths_without_shell_expansion() {
    assert_eq!(
        arguments(r#" composer require 'acme/log:^1 || ^2' "other/other:~1.2" --dev "#).unwrap(),
        ["require", "acme/log:^1 || ^2", "other/other:~1.2", "--dev"]
    );
    assert_eq!(
        arguments(r#"run-script code -- "C:\My Sites\foo" App\Main "" '$HOME' "#).unwrap(),
        [
            "run-script",
            "code",
            "--",
            r"C:\My Sites\foo",
            r"App\Main",
            "",
            "$HOME"
        ]
    );
    for bad in [
        "",
        "composer",
        "run 'oops",
        "x\ny",
        "x\0y",
        "self-update",
        "composer -v selfupdate",
        "install -d..",
        "--working-dir=.. update",
    ] {
        assert!(arguments(bad).is_err(), "{bad}");
    }
    assert_eq!(
        arguments("validate && erase").unwrap(),
        ["validate", "&&", "erase"]
    );
    assert_eq!(
        arguments("run-script test -- -d").unwrap(),
        ["run-script", "test", "--", "-d"]
    );
}

#[test]
fn parent_discovery_is_limited_to_a_conventional_document_root() {
    let t = tempfile::tempdir().unwrap();
    fs::write(t.path().join("composer.json"), "{}").unwrap();
    let public = t.path().join("public");
    fs::create_dir(&public).unwrap();
    assert_eq!(composer_dir(&public), t.path());
    assert_eq!(
        composer_dir(&t.path().join("sibling")),
        t.path().join("sibling")
    );
    assert_eq!(composer_dir(&public.join("public")), public.join("public"));
    fs::write(public.join("composer.json"), "{}").unwrap();
    assert_eq!(composer_dir(&public), public);
}

#[test]
fn status_and_commands_refuse_missing_projects_php_and_unverified_composer() {
    let t = tempfile::tempdir().unwrap();
    let m = Manager::open(t.path().join("workspace")).unwrap();
    assert!(m.project_cli("other").is_err());
    let mut cli = m.project_cli(&m.cfg.selected).unwrap();
    cli.settings.php.clear();
    let status = cli.status(false);
    assert!(status.php_issue.is_some() && status.latest.is_none() && status.installed.is_none());
    assert!(!t.path().join("workspace/runtimes").exists());
    let run = || cli.run("install", &AtomicBool::new(false), &mut |_| panic!());
    assert!(run().unwrap_err().contains("Install Composer"));
    let file = dist::phar(&cli.home);
    private_dir(file.parent().unwrap()).unwrap();
    fs::write(file, "<?php echo 'invalid';").unwrap();
    assert!(cli.status(false).issue.is_some());
    assert!(run().is_err());
}

fn run(cli: &ProjectCli, input: &str) -> String {
    let mut out = String::new();
    let code = cli
        .run(input, &AtomicBool::new(false), &mut |s| out.push_str(s))
        .unwrap();
    assert_eq!(code, 0, "{input}: {out}");
    out
}

fn prepare(cli: &ProjectCli) {
    let root = cli.working_dir().unwrap();
    // Both Composer's @php and a PATH lookup in a child script must use the
    // same interpreter as Composer. No project dependencies are fetched here.
    fs::write(
        root.join("probe.php"),
        r#"<?php
echo "TEST/",PHP_VERSION,"/",(int)extension_loaded("soap"),"/",getcwd(),"\n";
"#,
    )
    .unwrap();
    fs::write(
        root.join("composer.json"),
        r#"{
        "name":"liteamp/fixture", "description":"Temporary test", "license":"MIT",
        "repositories":[{"packagist.org":false}],
        "scripts":{"probe":["@php probe.php","php probe.php"]}
    }"#,
    )
    .unwrap();
}

fn verify_launcher(cli: &ProjectCli, version: &str) {
    let scratch = cli.temporary().unwrap();
    let ini = cli.ini(scratch.path()).unwrap();
    let phar = cli.verified_phar().unwrap();
    #[cfg(windows)]
    let mut terminal = {
        let mut cmd = Command::new("cmd.exe");
        cmd.args(["/d", "/c", "composer --version"]);
        cmd
    };
    #[cfg(unix)]
    let mut terminal = Command::new("composer");
    #[cfg(unix)]
    terminal.arg("--version");
    cli.configure(&mut terminal, scratch.path(), ini.as_deref(), Some(&phar))
        .unwrap();
    let output = terminal
        .current_dir(cli.working_dir().unwrap())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success() && text.contains(version), "{text}");
}

#[test]
#[ignore = "downloads signed Composer and requires LITEAMP_PHP"]
fn live_composer_project() {
    let t = tempfile::tempdir().unwrap();
    let mut m = Manager::open(t.path().join("workspace with spaces")).unwrap();
    let public = t.path().join("Example site/public");
    fs::create_dir_all(&public).unwrap();
    fs::write(public.parent().unwrap().join("composer.json"), "{}").unwrap();
    let mut p = m.cfg.current().clone();
    p.root = public.to_string_lossy().into_owned();
    m.save_project(p).unwrap();
    let cli = m.project_cli(&m.cfg.selected).unwrap();
    prepare(&cli);
    let initial = cli.status(false);
    assert!(initial.manifest && !initial.locked);
    assert!(initial.php_issue.is_none(), "{:?}", initial.php_issue);
    let installed = m.composer_installer().install(&mut |_, _| true).unwrap();
    assert_eq!(cli.status(false).installed, Some(installed.clone()));
    let output = run(&cli, "composer --version");
    assert!(
        output.contains(&installed) && output.contains(&initial.version),
        "{output}"
    );
    verify_launcher(&cli, &initial.version);
    run(&cli, "validate --no-check-publish");
    run(&cli, "install --no-progress");
    assert!(cli.status(false).locked);
    assert!(public
        .parent()
        .unwrap()
        .join("vendor/autoload.php")
        .is_file());
    assert!(!public.join("vendor").exists());
    let output = run(&cli, "run-script probe");
    assert_eq!(
        output
            .matches(&format!("TEST/{}/", initial.version))
            .count(),
        2,
        "{output}"
    );
    assert!(output.contains("Example site"));
    let mut errors = String::new();
    assert_ne!(
        cli.run(
            "not-a-real-composer-command",
            &AtomicBool::new(false),
            &mut |s| errors.push_str(s)
        )
        .unwrap(),
        0
    );
    assert!(!errors.is_empty());
    assert!(!m.running());
}

#[cfg(windows)]
#[test]
#[ignore = "downloads Composer and psr/log and requires LITEAMP_PHP and a different LITEAMP_PHP_ALT with SOAP"]
fn live_composer_windows_versions() {
    use crate::PhpRuntime;
    let t = tempfile::tempdir().unwrap();
    let mut m = Manager::open(t.path().join("workspace")).unwrap();
    let original = m.cfg.selected.clone();
    let mut p = m.cfg.current().clone();
    let alt = PhpRuntime {
        php: env::var("LITEAMP_PHP_ALT").unwrap(),
        fpm: String::new(),
    };
    let second = t.path().join("second");
    fs::create_dir(&second).unwrap();
    p.id.clear();
    p.host.clear();
    p.port += 1;
    p.name = "Second".to_owned();
    p.root = second.to_string_lossy().into_owned();
    p.php_runtime = Some(alt.clone());
    m.save_project(p).unwrap();
    let mut optional: Vec<_> = m
        .php_extensions(&alt)
        .unwrap()
        .extensions
        .into_iter()
        .filter(|e| !e.built_in && (e.enabled || e.name == "soap"))
        .map(|e| e.name)
        .collect();
    m.save_php_extensions(&alt, optional.clone(), Default::default())
        .unwrap();
    let a = m.project_cli(&original).unwrap();
    let b = m.project_cli(&m.cfg.selected).unwrap();
    m.composer_installer().install(&mut |_, _| true).unwrap();
    prepare(&a);
    prepare(&b);
    let av = a.status(false).version;
    let bv = b.status(false).version;
    assert_ne!(av, bv);
    for (cli, version, soap) in [(&a, &av, 0), (&b, &bv, 1)] {
        assert!(run(cli, "--version").contains(version));
        let output = run(cli, "probe");
        assert_eq!(
            output.matches(&format!("TEST/{version}/{soap}/")).count(),
            2,
            "{output}"
        );
        verify_launcher(cli, version);
    }
    // End-to-end package access in a disposable project with no plugins.
    fs::write(
        second.join("composer.json"),
        r#"{"name":"liteamp/test","license":"MIT"}"#,
    )
    .unwrap();
    run(
        &b,
        "require psr/log:3.0.2 --no-plugins --no-scripts --no-progress",
    );
    assert!(second
        .join("vendor/psr/log/src/LoggerInterface.php")
        .is_file());
    assert!(!a.root.join("vendor").exists());
    optional.retain(|s| s != "openssl");
    m.save_php_extensions(&alt, optional, Default::default())
        .unwrap();
    let changed = m.project_cli(&m.cfg.selected).unwrap();
    assert!(changed.status(false).php_issue.unwrap().contains("openssl"));
    assert!(a.status(false).php_issue.is_none());
}
