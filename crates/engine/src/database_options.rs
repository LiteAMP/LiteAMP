//! Typed developer settings. Only these validated values can become server options.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct MysqlOptions {
    pub max_connections: u16,
    pub buffer_pool_mb: u32,
    pub max_packet_mb: u16,
    pub wait_timeout_sec: u32,
    pub slow_query_log: bool,
    pub long_query_ms: u32,
}

impl Default for MysqlOptions {
    fn default() -> Self {
        Self {
            max_connections: 32,
            buffer_pool_mb: 32,
            max_packet_mb: 64,
            wait_timeout_sec: 28_800,
            slow_query_log: false,
            long_query_ms: 10_000,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct PostgresOptions {
    pub max_connections: u16,
    pub shared_buffers_mb: u32,
    pub work_mem_mb: u16,
    pub maintenance_work_mem_mb: u16,
    pub statement_timeout_ms: u32,
    pub slow_query_ms: i32,
}

impl Default for PostgresOptions {
    fn default() -> Self {
        Self {
            max_connections: 32,
            shared_buffers_mb: 32,
            work_mem_mb: 4,
            maintenance_work_mem_mb: 64,
            statement_timeout_ms: 0,
            slow_query_ms: -1,
        }
    }
}

fn range(label: &str, value: impl Into<i64>, low: i64, high: i64) -> Result<(), String> {
    if !(low..=high).contains(&value.into()) {
        return Err(format!("{label} must be between {low} and {high}."));
    }
    Ok(())
}

impl MysqlOptions {
    pub fn validate(&self) -> Result<(), String> {
        range(
            "MySQL / MariaDB maximum connections",
            self.max_connections,
            10,
            500,
        )?;
        range(
            "MySQL / MariaDB buffer pool (MB)",
            self.buffer_pool_mb,
            16,
            4096,
        )?;
        range(
            "MySQL / MariaDB maximum packet size (MB)",
            self.max_packet_mb,
            1,
            1024,
        )?;
        range(
            "MySQL / MariaDB idle timeout (seconds)",
            self.wait_timeout_sec,
            30,
            86_400,
        )?;
        range(
            "MySQL / MariaDB slow query threshold (ms)",
            self.long_query_ms,
            0,
            60_000,
        )
    }
}

impl PostgresOptions {
    pub fn validate(&self) -> Result<(), String> {
        range(
            "PostgreSQL maximum connections",
            self.max_connections,
            10,
            500,
        )?;
        range(
            "PostgreSQL shared buffers (MB)",
            self.shared_buffers_mb,
            16,
            4096,
        )?;
        range("PostgreSQL work memory (MB)", self.work_mem_mb, 1, 256)?;
        range(
            "PostgreSQL maintenance memory (MB)",
            self.maintenance_work_mem_mb,
            1,
            1024,
        )?;
        range(
            "PostgreSQL statement timeout (ms)",
            self.statement_timeout_ms,
            0,
            3_600_000,
        )?;
        range(
            "PostgreSQL slow query threshold (ms)",
            self.slow_query_ms,
            -1,
            3_600_000,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn missing_fields_preserve_lightweight_defaults() {
        let mysql = serde_json::from_str::<MysqlOptions>(r#"{"slowQueryLog":true}"#).unwrap();
        assert_eq!(
            mysql,
            MysqlOptions {
                slow_query_log: true,
                ..Default::default()
            }
        );
        assert_eq!(
            serde_json::to_value(MysqlOptions::default()).unwrap(),
            json!({
                "maxConnections":32, "bufferPoolMb":32, "maxPacketMb":64, "waitTimeoutSec":28800,
                "slowQueryLog":false, "longQueryMs":10000
            })
        );
        let postgres = serde_json::from_str::<PostgresOptions>("{}").unwrap();
        assert_eq!(
            serde_json::to_value(postgres).unwrap(),
            json!({
                "maxConnections":32, "sharedBuffersMb":32, "workMemMb":4, "maintenanceWorkMemMb":64,
                "statementTimeoutMs":0, "slowQueryMs":-1
            })
        );
    }

    fn bounds<T: serde::de::DeserializeOwned>(
        validate: fn(&T) -> Result<(), String>,
        fields: &[(&str, i32, i32)],
    ) {
        for &(field, min, max) in fields {
            for n in [min - 1, min, max, max + 1] {
                let value = serde_json::from_value::<T>(json!({(field): n}));
                assert_eq!(
                    value.is_ok_and(|v| validate(&v).is_ok()),
                    (min..=max).contains(&n),
                    "{field} = {n}",
                );
            }
        }
    }

    #[test]
    fn accepts_inclusive_limits_and_rejects_outliers() {
        bounds(
            MysqlOptions::validate,
            &[
                ("maxConnections", 10, 500),
                ("bufferPoolMb", 16, 4096),
                ("maxPacketMb", 1, 1024),
                ("waitTimeoutSec", 30, 86400),
                ("longQueryMs", 0, 60000),
            ],
        );
        bounds(
            PostgresOptions::validate,
            &[
                ("maxConnections", 10, 500),
                ("sharedBuffersMb", 16, 4096),
                ("workMemMb", 1, 256),
                ("maintenanceWorkMemMb", 1, 1024),
                ("statementTimeoutMs", 0, 3600000),
                ("slowQueryMs", -1, 3600000),
            ],
        );
    }
}
