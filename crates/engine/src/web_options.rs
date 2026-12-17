//! Typed, bounded options for LiteAMP's private Apache and PHP configurations.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Error,
    #[default]
    Warn,
    Info,
    Debug,
}

impl LogLevel {
    fn directive(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct ApacheOptions {
    pub timeout_sec: u16,
    pub keep_alive: bool,
    pub keep_alive_timeout_sec: u16,
    pub max_keep_alive_requests: u16,
    pub log_level: LogLevel,
    pub front_controller: bool,
}

impl Default for ApacheOptions {
    fn default() -> Self {
        Self {
            timeout_sec: 60,
            keep_alive: true,
            keep_alive_timeout_sec: 5,
            max_keep_alive_requests: 100,
            log_level: LogLevel::Warn,
            front_controller: true,
        }
    }
}

impl ApacheOptions {
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=3600).contains(&self.timeout_sec) {
            return Err("Set Apache's timeout to 1–3600 seconds.".into());
        }
        if !(1..=120).contains(&self.keep_alive_timeout_sec) {
            return Err("Set Apache's keep-alive timeout to 1–120 seconds.".into());
        }
        if self.max_keep_alive_requests > 10_000 {
            return Err("Set the maximum keep-alive requests to 0–10000.".into());
        }
        Ok(())
    }

    pub(crate) fn directives(&self) -> String {
        format!(
            "Timeout {}\nKeepAlive {}\nKeepAliveTimeout {}\nMaxKeepAliveRequests {}\nLogLevel {}",
            self.timeout_sec,
            on_off(self.keep_alive),
            self.keep_alive_timeout_sec,
            self.max_keep_alive_requests,
            self.log_level.directive()
        )
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct PhpOptions {
    pub debug: bool,
    pub memory_mb: u32,
    pub upload_mb: u32,
    pub post_mb: u32,
    pub max_execution_sec: u32,
    pub max_input_sec: u32,
    pub max_input_vars: u32,
    pub max_file_uploads: u16,
    pub opcache: bool,
}

impl Default for PhpOptions {
    fn default() -> Self {
        Self {
            debug: false,
            memory_mb: 256,
            upload_mb: 32,
            // Leave room for multipart form data around a 32 MB file.
            post_mb: 40,
            max_execution_sec: 30,
            max_input_sec: 60,
            max_input_vars: 1000,
            max_file_uploads: 20,
            opcache: false,
        }
    }
}

impl PhpOptions {
    pub fn validate(&self) -> Result<(), String> {
        if !(32..=4096).contains(&self.memory_mb) {
            return Err("Set PHP's memory limit to 32–4096 MB.".into());
        }
        if !(1..=2048).contains(&self.upload_mb) {
            return Err("Set PHP's upload limit to 1–2048 MB.".into());
        }
        if !(2..=4096).contains(&self.post_mb) || self.post_mb <= self.upload_mb {
            return Err(
                "Set PHP's POST limit to 2–4096 MB, above the single-file upload limit.".into(),
            );
        }
        if self.max_execution_sec > 3600 {
            return Err("Set PHP's execution timeout to 0–3600 seconds.".into());
        }
        if self.max_input_sec > 3600 {
            return Err("Set PHP's input timeout to 0–3600 seconds.".into());
        }
        if !(100..=100_000).contains(&self.max_input_vars) {
            return Err("Set PHP's maximum input variables to 100–100000.".into());
        }
        if !(1..=500).contains(&self.max_file_uploads) {
            return Err("Set PHP's maximum file uploads to 1–500.".into());
        }
        Ok(())
    }

    // Use identical INI entries for Apache's PHP module and FPM startup.
    // Recheck timestamps on every request so edits are reflected immediately.
    pub(crate) fn directives(&self, log_only: bool) -> String {
        let reporting = if self.debug {
            "E_ALL"
        } else {
            "E_ALL & ~E_DEPRECATED & ~E_USER_DEPRECATED"
        };
        format!(
            "display_errors={}\n\
             error_reporting={reporting}\n\
             memory_limit={}M\n\
             upload_max_filesize={}M\n\
             post_max_size={}M\n\
             max_execution_time={}\n\
             max_input_time={}\n\
             max_input_vars={}\n\
             max_file_uploads={}\n\
             opcache.enable={}\n\
             opcache.validate_timestamps=1\n\
             opcache.revalidate_freq=0",
            on_off(self.debug && !log_only),
            self.memory_mb,
            self.upload_mb,
            self.post_mb,
            self.max_execution_sec,
            self.max_input_sec,
            self.max_input_vars,
            self.max_file_uploads,
            on_off(self.opcache)
        )
    }
}

fn on_off(enabled: bool) -> &'static str {
    if enabled {
        "On"
    } else {
        "Off"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json, to_value};

    #[test]
    fn web_options_support_partial_settings_and_reject_untrusted_directives() {
        let apache: ApacheOptions = from_value(json!({"logLevel":"info"})).unwrap();
        assert_eq!(apache.log_level, LogLevel::Info);
        assert_eq!(to_value(apache).unwrap()["keepAliveTimeoutSec"], 5);
        let php: PhpOptions = from_value(json!({"memoryMb":128})).unwrap();
        assert_eq!(php.memory_mb, 128);
        assert_eq!(to_value(php).unwrap()["maxExecutionSec"], 30);
        assert!(from_value::<ApacheOptions>(json!({"logLevel":"info\nInclude *"})).is_err());
        assert!(from_value::<PhpOptions>(json!({"uploadMb":"4M\ndisplay_errors=On"})).is_err());
        assert!(from_value::<PhpOptions>(json!({"maxInputVars":-1})).is_err());
    }

    #[test]
    fn web_option_limits_are_inclusive() {
        for (field, min, max) in [
            ("timeoutSec", 1, 3600),
            ("keepAliveTimeoutSec", 1, 120),
            ("maxKeepAliveRequests", 0, 10_000),
        ] {
            for value in [min - 1, min, max, max + 1] {
                let options = from_value::<ApacheOptions>(json!({(field):value}));
                assert_eq!(
                    options.is_ok_and(|o| o.validate().is_ok()),
                    (min..=max).contains(&value),
                    "{field} = {value}"
                );
            }
        }
        for (field, min, max) in [
            ("memoryMb", 32, 4096),
            ("uploadMb", 1, 2048),
            ("postMb", 2, 4096),
            ("maxExecutionSec", 0, 3600),
            ("maxInputSec", 0, 3600),
            ("maxInputVars", 100, 100_000),
            ("maxFileUploads", 1, 500),
        ] {
            for value in [min - 1, min, max, max + 1] {
                let mut data = json!({"postMb":4096, "uploadMb":1});
                data[field] = json!(value);
                let options = from_value::<PhpOptions>(data);
                assert_eq!(
                    options.is_ok_and(|o| o.validate().is_ok()),
                    (min..=max).contains(&value),
                    "{field} = {value}"
                );
            }
        }
        assert!(PhpOptions {
            post_mb: 32,
            ..Default::default()
        }
        .validate()
        .is_err());
    }

    #[test]
    fn debug_logs_all_errors_without_writing_them_into_joomla_pages() {
        let php = PhpOptions::default();
        let normal = php.directives(false);
        assert!(normal.contains("display_errors=Off\n"));
        assert!(normal.contains("error_reporting=E_ALL & ~E_DEPRECATED & ~E_USER_DEPRECATED\n"));
        assert!(normal.contains("opcache.enable=Off\n"));
        let debug = PhpOptions { debug: true, ..php };
        assert!(debug
            .directives(false)
            .contains("display_errors=On\nerror_reporting=E_ALL\n"));
        assert!(debug
            .directives(true)
            .contains("display_errors=Off\nerror_reporting=E_ALL\n"));
    }
}
