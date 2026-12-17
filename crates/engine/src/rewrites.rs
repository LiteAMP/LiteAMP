//! Per-site routing. The default never reads project-owned Apache directives.
use crate::{web, RewriteMode};
use std::path::Path;

pub(crate) fn directives(
    config: &web::WebConfig<'_>,
    root: &Path,
    modules: &Path,
) -> Result<(String, String), String> {
    rules(
        config.rewrite,
        config.apache_options.front_controller,
        root,
        modules,
    )
}

fn rules(
    mode: RewriteMode,
    default_front_controller: bool,
    root: &Path,
    modules: &Path,
) -> Result<(String, String), String> {
    let fallback = match mode {
        RewriteMode::Inherit => default_front_controller && root.join("index.php").is_file(),
        RewriteMode::FilesOnly => false,
        RewriteMode::FrontController => {
            if !root.join("index.php").is_file() {
                return Err("The selected document root has no index.php. Choose the public folder or change URL rewrites in Project settings.".into());
            }
            true
        }
        RewriteMode::Htaccess => {
            // Keep all overrides local to the selected document root. Limit
            // Options to the flags used by common CMS and framework files.
            // Never grant broad FileInfo, arbitrary handlers or script aliases.
            let mut load = String::new();
            for name in ["rewrite", "headers"] {
                let module = web::path(&modules.join(format!("mod_{name}.so")))?;
                load.push_str(&format!(
                    "<IfModule !{name}_module>\nLoadModule {name}_module \"{module}\"\n</IfModule>\n"
                ));
            }
            let directory = "Options +FollowSymLinks\n  \
                AllowOverride Options=FollowSymLinks,Indexes,MultiViews\n  \
                AllowOverrideList RewriteEngine RewriteBase RewriteCond RewriteRule RewriteOptions Header RequestHeader Redirect RedirectMatch ErrorDocument DirectoryIndex";
            return Ok((load, directory.into()));
        }
    };
    Ok((
        String::new(),
        if fallback {
            "FallbackResource /index.php".into()
        } else {
            String::new()
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routing_defaults_are_compatible_and_overrides_are_explicit() {
        use RewriteMode::*;
        let dir = tempfile::tempdir().unwrap();
        let config = |mode, default| rules(mode, default, dir.path(), dir.path());
        assert_eq!(config(Inherit, true).unwrap(), Default::default());
        assert!(config(FrontController, false).is_err());
        std::fs::write(dir.path().join("index.php"), "").unwrap();
        std::fs::write(dir.path().join(".htaccess"), "RewriteEngine On").unwrap();
        assert_eq!(config(Inherit, false).unwrap(), Default::default());
        assert_eq!(config(FilesOnly, true).unwrap(), Default::default());
        let fallback = config(Inherit, true).unwrap();
        assert_eq!(fallback, config(FrontController, false).unwrap());
        assert_eq!(fallback.1, "FallbackResource /index.php");
        assert!(fallback.0.is_empty());
        let (modules, directory) = config(Htaccess, true).unwrap();
        assert!(modules.contains("mod_rewrite.so") && modules.contains("mod_headers.so"));
        assert!(directory.contains("AllowOverrideList RewriteEngine"));
        for forbidden in [
            "AllowOverride All",
            "FallbackResource",
            "SetHandler",
            "ExecCGI",
        ] {
            assert!(!directory.contains(forbidden));
        }
    }
}
