use super::{Manager, Targets};
use crate::{
    extensions::{key, Inspection, Profile},
    PhpExtensions, PhpRuntime, XdebugOptions,
};
use std::path::Path;

impl Manager {
    pub fn saved_xdebug_path(&self, runtime: &PhpRuntime) -> Option<&str> {
        self.cfg
            .php_extensions
            .get(&key(&runtime.php))?
            .xdebug
            .path
            .as_deref()
    }

    fn inspect_php(&self, runtime: &PhpRuntime) -> Result<Inspection, String> {
        // Never accept a new command from the extension picker. Only execute
        // a PHP binary already configured or discovered by the engine.
        if !self
            .php_versions()
            .iter()
            .any(|v| v.php == runtime.php && v.fpm == runtime.fpm)
        {
            return Err("This PHP installation is unavailable. Refresh the runtime list.".into());
        }
        runtime.validate()?;
        Inspection::new(Path::new(&runtime.php))
    }

    fn sites_using(&self, build: &str) -> Vec<String> {
        self.cfg
            .projects
            .iter()
            .filter(|p| {
                let binary = p
                    .php_runtime
                    .as_ref()
                    .map_or(&self.cfg.settings.php, |r| &r.php);
                !binary.is_empty() && key(binary) == build
            })
            .map(|p| p.id.clone())
            .collect()
    }

    fn describe_php(&self, build: &str, inspection: &Inspection) -> PhpExtensions {
        let mut sites = Vec::new();
        let mut running = Vec::new();
        for id in self.sites_using(build) {
            if let Ok(p) = self.cfg.project(&id) {
                sites.push(p.name.clone());
                if self.targets(&id).web {
                    running.push(p.name.clone());
                }
            }
        }
        inspection.describe(
            &self.home,
            self.cfg.php_extensions.get(build),
            sites,
            running,
        )
    }

    pub fn php_extensions(&mut self, runtime: &PhpRuntime) -> Result<PhpExtensions, String> {
        self.reconcile();
        let inspection = self.inspect_php(runtime)?;
        Ok(self.describe_php(&key(&runtime.php), &inspection))
    }

    pub fn install_xdebug(&mut self, runtime: &PhpRuntime) -> Result<PhpExtensions, String> {
        let inspection = self.inspect_php(runtime)?;
        inspection.install(&self.home)?;
        Ok(self.describe_php(&key(&runtime.php), &inspection))
    }

    pub fn save_php_extensions(
        &mut self,
        runtime: &PhpRuntime,
        enabled: Vec<String>,
        xdebug: XdebugOptions,
    ) -> Result<PhpExtensions, String> {
        self.reconcile();
        let inspection = self.inspect_php(runtime)?;
        let build = key(&runtime.php);
        let profile = inspection.validate(
            &self.home,
            Path::new(&runtime.php),
            enabled,
            xdebug,
            self.cfg.settings.php_options.opcache,
        )?;
        if self.cfg.php_extensions.get(&build) != Some(&profile) {
            self.apply_extensions(&build, profile)?;
        }
        Ok(self.describe_php(&build, &inspection))
    }

    // The manager lock spans the operation. Keep all databases and unrelated
    // sites alive. Reload one web server at a time, committing only after the
    // last server reports that it loaded all requested modules.
    fn apply_extensions(&mut self, build: &str, profile: Profile) -> Result<(), String> {
        let ids = self.sites_using(build);
        let web = Targets {
            web: true,
            ..Targets::default()
        };
        let mut stopped = Vec::new();
        let previous = self.cfg.php_extensions.insert(build.to_owned(), profile);
        let result = (|| {
            for id in &ids {
                if !self.targets(id).web {
                    continue;
                }
                self.stop_targets(id, web)?;
                stopped.push(id);
                self.start_targets(id, web, None)?;
            }
            self.cfg.persist(&self.home)
        })();
        if let Err(error) = result {
            if let Some(old) = previous {
                self.cfg.php_extensions.insert(build.to_owned(), old);
            } else {
                self.cfg.php_extensions.remove(build);
            }
            let mut failed = Vec::new();
            for id in stopped {
                if let Err(reason) = self
                    .stop_targets(id, web)
                    .and_then(|_| self.start_targets(id, web, None))
                {
                    self.record_for(
                        id,
                        "PHP",
                        format!("Could not restore PHP extensions. {reason}"),
                    );
                    failed.push(self.cfg.project(id)?.name.clone());
                }
            }
            if !failed.is_empty() {
                return Err(format!(
                    "{error} Check the logs and restart {}.",
                    failed.join(", ")
                ));
            }
            return Err(format!("{error} Previous PHP settings restored."));
        }
        for id in ids {
            self.record_for(&id, "PHP", "Extension settings updated for this PHP build.");
        }
        Ok(())
    }
}
