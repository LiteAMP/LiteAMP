mod child_group;
pub mod composer;
mod composer_dist;
mod composer_process;
mod config;
mod discovery;
pub use discovery::{DiscoveredProject, Discovery, DiscoveryScan};
mod extensions;
mod xdebug;
pub use extensions::{PhpExtensions, XdebugOptions};
mod php_versions;
mod rewrites;
mod router;
pub use php_versions::PhpVersion;
pub mod database_options;
pub mod db;
pub mod domains;
pub mod mail;
#[cfg(any(unix, test))]
pub mod sendmail;
mod tls;
pub use tls::SecurityInfo;
mod manager;
pub use manager::database_tools::{DatabaseSnapshot, QueryResult};
pub use manager::site_tools::{SiteProgress, SiteSnapshot};
pub use manager::templates::{
    refresh_template_catalog, template_catalog, CreateTemplate, TemplateCatalog, TemplateId,
    TemplateProgress,
};
#[cfg(test)]
mod manager_tests;
pub mod packages;
#[cfg(test)]
mod performance_tests;
#[cfg(windows)]
mod releases;
#[cfg(test)]
mod site_tests;
#[cfg(test)]
mod stack_tests;
#[cfg(unix)]
mod unix_updates;
mod vault;
pub mod web;
pub mod web_options;
pub use config::{
    suggested_root, write_atomic, LaunchPreferences, PhpRuntime, Project, RewriteMode, Settings,
};
pub use manager::{Action, Log, Manager, Service, ServiceId, Snapshot};
pub use packages::{Catalog, RuntimePackage};
pub use vault::Credentials;
#[cfg(windows)]
mod mysql_verify;
