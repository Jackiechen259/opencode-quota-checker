//! Shared application state.
//!
//! One `AppState` instance lives in the Tauri manager and is shared by the
//! main window, the floating window, the tray, the monitor task and every IPC
//! command. The frontend never mirrors this state; it receives snapshots and
//! events.

use crate::config::{AppConfig, FloatLayout};
use crate::credential_task::CredentialCheckResult;
use crate::error::AppError;
use crate::float::FloatRuntime;
pub use crate::float::FloatStateDto;
use crate::go_history::GoHistory;
use opencode_core::{
    BillingReport, GoActivityDay, GoActivityReport, GoStatusReport, QuotaService, TokenUsageDay,
    TokenUsagePeriod, TokenUsageReport, UsageReport,
};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, RwLock};
use tokio::sync::watch;

/// Configuration watched by the background monitor task.
///
/// `None` disables the loop; `Some` carries the interval for the next cycle.
#[derive(Debug, Clone, Copy)]
pub struct MonitorConfig {
    pub interval_secs: u64,
}

/// Lifecycle of the system-keyring availability check.
///
/// A check either completes into a terminal phase or times out; no error path
/// may leave the state machine on [`CredentialPhase::Checking`], so the UI
/// can never be stuck on "正在检查系统钥匙串…" forever.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CredentialPhase {
    /// The initial or retried keyring check is in flight.
    #[default]
    Checking,
    /// A cookie is stored and readable.
    Available,
    /// No cookie is stored (normal first-run state).
    Missing,
    /// The keyring failed; `error` carries the details.
    Error,
    /// The keyring did not answer within the soft deadline.
    Timeout,
}

/// Keyring availability reported during startup.
#[derive(Debug, Default)]
pub struct CredentialStatus {
    pub phase: CredentialPhase,
    pub available: bool,
    pub error: Option<AppError>,
}

/// Latest usage request state shared with the frontend.
#[derive(Debug, Default)]
pub struct UsageState {
    pub report: Option<UsageReport>,
    /// Latest raw dashboard response, held only in memory.
    pub raw: Option<String>,
    pub loading: bool,
    pub raw_loading: bool,
    pub error: Option<AppError>,
    pub last_success_ms: Option<i64>,
}

/// Latest workspace token-usage request state shared with the frontend.
///
/// Token usage is a separate, best-effort data source: failures here must never
/// leak into [`UsageState`], the monitor's quota error, or notifications.
#[derive(Debug, Default)]
pub struct TokenUsageState {
    pub report: Option<TokenUsageReport>,
    /// Daily rows from the 90-day Console export, oldest first.
    pub daily: Vec<TokenUsageDay>,
    /// Exact Go subscription period, absent until a status fetch succeeds.
    pub period: Option<TokenUsagePeriod>,
    pub loading: bool,
    pub error: Option<AppError>,
    pub last_success_ms: Option<i64>,
    /// Last request attempt in milliseconds; drives the 5-minute throttle.
    pub last_attempt_ms: Option<i64>,
    /// Incremented whenever credentials are replaced or cleared so a slow
    /// response from the previous key can never overwrite the new state.
    pub generation: u64,
}

/// Latest on-demand Go overview state (status, activity, billing).
///
/// This data is only fetched while the Go page is open; it is deliberately
/// separate from the monitor's quota/token state so a Console 403/400 can never
/// disturb the dashboard, alerts, tray, or floating window.
#[derive(Debug, Default)]
pub struct GoOverviewState {
    pub status: Option<GoStatusReport>,
    pub activity: Option<GoActivityReport>,
    pub billing: Option<BillingReport>,
    pub status_error: Option<AppError>,
    pub activity_error: Option<AppError>,
    pub billing_error: Option<AppError>,
    pub loading: bool,
    pub last_success_ms: Option<i64>,
    /// Last request attempt in milliseconds; drives the on-demand cache.
    pub last_attempt_ms: Option<i64>,
    /// Credential generation guard for in-flight responses.
    pub generation: u64,
}

/// Monitoring and notification deduplication state.
#[derive(Debug, Default)]
pub struct MonitorState {
    /// Whether the monitor is enabled by configuration.
    pub enabled: bool,
    /// Configured polling interval in seconds.
    pub interval_secs: u64,
    /// Whether a fetch is currently in flight.
    pub loading: bool,
    /// Timestamp of the last successful fetch.
    pub last_fetch_ms: Option<i64>,
    /// Latest fetch error while retaining any previous report.
    pub error: Option<AppError>,
    /// Last alerted subscription cycle per quota window (deduplication).
    pub last_alerted: HashMap<String, i64>,
    /// Latest notification delivery error.
    pub notification_error: Option<AppError>,
}

/// Lifecycle of the updater state machine; mirrors the archived client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    Available,
    Downloading,
    ReadyToInstall,
    Installing,
    UpToDate,
    Error,
}

impl UpdateStatus {
    /// Whether an update request should be refused to avoid concurrency.
    pub fn busy(self) -> bool {
        matches!(self, Self::Checking | Self::Downloading | Self::Installing)
    }
}

/// Update state; `available` holds the plugin update object (never crossed
/// over IPC) and `downloaded` holds the verified package bytes in memory.
#[derive(Default)]
pub struct UpdateState {
    pub status: UpdateStatus,
    pub available: Option<tauri_plugin_updater::Update>,
    /// Verified package bytes from the plugin download.
    pub downloaded: Option<Vec<u8>>,
    pub downloaded_version: Option<String>,
    /// Bytes downloaded so far and total bytes when known.
    pub progress: Option<(u64, Option<u64>)>,
    pub error: Option<AppError>,
    pub last_checked_ms: Option<i64>,
    pub banner_dismissed: bool,
}

/// The single state container shared by every window and background task.
///
/// # Lock ordering
///
/// Global lock order (highest to lowest priority): **credentials → config →
/// tray → monitor → floating → updater → usage → token_usage → go_overview →
/// go_history**. The `tray_error` / `config_error` `RwLock`s are leaf resources
/// and never nested; `go_history` is a leaf as well (it performs no IO while
/// locked).
///
/// Hard rules enforced across the crate:
///
/// * No function may hold two guards at the same time. Every acquisition is
///   either a statement temporary or inside its own block that drops the
///   guard before the next acquisition. If two locks ever need to be held
///   together, acquire them in the documented order and add a comment here.
/// * No `std::sync::MutexGuard` may be held across an `await` or across a
///   call that can acquire another lock (including `persist_config`,
///   `status_dto`, `configured`, `push_monitor_config`).
/// * A guard must never be acquired as a temporary inside an `if`/`while`
///   condition: the temporary lives until the end of the whole statement,
///   which silently nests the lock. Bind the value explicitly instead.
pub struct AppState {
    pub config: Mutex<AppConfig>,
    pub usage: Mutex<UsageState>,
    pub token_usage: Mutex<TokenUsageState>,
    pub go_overview: Mutex<GoOverviewState>,
    /// Local daily Go history that backs the year heatmap.
    ///
    /// Persisted separately from the config and shared by every session; the
    /// Console only reports the current period, so this is the app's memory of
    /// older days. Leaf resource: no IO happens while the guard is held.
    pub go_history: Mutex<GoHistory>,
    pub monitor: Mutex<MonitorState>,
    pub floating: Mutex<FloatRuntime>,
    pub updater: Mutex<UpdateState>,
    pub credentials: Mutex<CredentialStatus>,
    /// Tray handle; `None` when the tray failed to initialize.
    pub tray: Mutex<Option<crate::tray::TrayHandle>>,
    pub tray_error: RwLock<Option<String>>,
    /// Error from the startup config load (corrupt file), shown in settings.
    pub config_error: RwLock<Option<AppError>>,
    pub config_loaded: AtomicBool,
    /// Set before the process exits so floating-window close bookkeeping does
    /// not overwrite the persisted `float_open` intent.
    shutting_down: AtomicBool,
    /// Cloneable HTTP + parsing service.
    pub service: QuotaService,
    /// Drives the background monitor task.
    pub monitor_tx: watch::Sender<Option<MonitorConfig>>,
}

impl AppState {
    /// Creates fresh state before any config load.
    pub fn new(service: QuotaService, monitor_tx: watch::Sender<Option<MonitorConfig>>) -> Self {
        Self {
            config: Mutex::new(AppConfig::default()),
            usage: Mutex::new(UsageState::default()),
            token_usage: Mutex::new(TokenUsageState::default()),
            go_overview: Mutex::new(GoOverviewState::default()),
            go_history: Mutex::new(GoHistory::default()),
            monitor: Mutex::new(MonitorState::default()),
            floating: Mutex::new(FloatRuntime::default()),
            updater: Mutex::new(UpdateState::default()),
            // The initial keyring check starts in the Checking phase; the
            // background check task applies the terminal outcome.
            credentials: Mutex::new(CredentialStatus::default()),
            tray: Mutex::new(None),
            tray_error: RwLock::new(None),
            config_error: RwLock::new(None),
            config_loaded: AtomicBool::new(false),
            shutting_down: AtomicBool::new(false),
            service,
            monitor_tx,
        }
    }

    /// Reports whether an OpenCode API key is configured.
    ///
    /// The workspace identifier is optional: a personal API key is already bound
    /// to the workspace it was created in, and only selects the
    /// `x-opencode-org-id` header when the user supplies one.
    pub fn configured(&self) -> bool {
        self.credentials.lock().expect("credential mutex").available
    }

    /// Applies a freshly loaded/saved config to the live state.
    ///
    /// The floating-window fields are deliberately not copied into the
    /// runtime: `float_open` is the persisted intent read by the controller on
    /// launch, while the live window state is owned by
    /// `float::controller`. Copying one into the other here is what previously
    /// let a settings save mark an open window as closed.
    pub fn apply_config(&self, config: AppConfig) {
        *self.config.lock().expect("config mutex") = config.clone();
        self.config_loaded.store(true, Ordering::SeqCst);
        {
            let mut monitor = self.monitor.lock().expect("monitor mutex");
            monitor.enabled = config.monitor_enabled;
            monitor.interval_secs = config.monitor_interval_secs;
        }
        self.push_monitor_config();
    }

    /// Applies one keyring-check outcome to the credential state.
    ///
    /// Every terminal outcome leaves [`CredentialPhase::Checking`]; the only
    /// way back into `Checking` is a new check (startup or explicit retry).
    pub fn apply_credential_check(&self, result: CredentialCheckResult) {
        let mut credentials = self.credentials.lock().expect("credential mutex");
        match result {
            CredentialCheckResult::Available => {
                credentials.phase = CredentialPhase::Available;
                credentials.available = true;
                credentials.error = None;
            }
            CredentialCheckResult::Missing => {
                credentials.phase = CredentialPhase::Missing;
                credentials.available = false;
                credentials.error = None;
            }
            CredentialCheckResult::Error(error) => {
                credentials.phase = CredentialPhase::Error;
                credentials.available = false;
                credentials.error = Some(error);
            }
            CredentialCheckResult::Timeout => {
                credentials.phase = CredentialPhase::Timeout;
                credentials.available = false;
                credentials.error = Some(crate::credential_task::timeout_error("读取"));
            }
        }
    }

    /// Applies a persisted floating-window layout and leaves the docked state.
    ///
    /// `AppConfig.float_mode` is the single source of truth for the persisted
    /// layout; `FloatRuntime` only carries the transient dock flag. The two
    /// guards are taken one at a time and never nested (lock-ordering rules on
    /// `AppState`); the config is updated first to honor the documented order.
    pub fn apply_float_layout(&self, layout: FloatLayout) {
        self.config.lock().expect("config mutex").float_mode = layout;
        self.floating.lock().expect("float mutex").clear_docked();
    }

    /// Marks the process as exiting.
    ///
    /// Floating-window close bookkeeping checks this flag so an exit-initiated
    /// close cannot persist `float_open = false` and lose the restore intent.
    pub fn begin_shutdown(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
    }

    /// Whether the process is exiting.
    pub fn is_shutting_down(&self) -> bool {
        self.shutting_down.load(Ordering::SeqCst)
    }

    /// Pushes the current monitor configuration to the background task.
    ///
    /// Never holds a lock while calling `configured()`: `std::sync::Mutex`
    /// is not reentrant, and doing so deadlocks the caller thread.
    pub fn push_monitor_config(&self) {
        let configured = self.configured();
        let (enabled, interval_secs) = {
            let config = self.config.lock().expect("config mutex");
            (config.monitor_enabled, config.monitor_interval_secs)
        };
        let payload = (configured && enabled).then_some(MonitorConfig { interval_secs });
        let _ = self.monitor_tx.send(payload);
    }
}

// ---------------------------------------------------------------------------
// Serializable DTOs crossing the IPC boundary
// ---------------------------------------------------------------------------

/// Boot-critical subset of the app status, returned by `get_boot_status`.
///
/// Deliberately small: the startup UI only needs the version, config load
/// state and the credential phase. It never touches the tray, monitor,
/// floating-window or updater state, so a wedged subsystem (e.g. a poisoned
/// updater mutex) can never prevent the main window from booting.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BootStatusDto {
    pub version: String,
    pub configured: bool,
    pub config_loaded: bool,
    pub config_error: Option<AppError>,
    pub credentials: CredentialStatusDto,
}

/// Snapshot returned by `get_app_status`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStatusDto {
    pub version: String,
    pub configured: bool,
    pub config_loaded: bool,
    pub config_error: Option<AppError>,
    pub credentials: CredentialStatusDto,
    pub tray_available: bool,
    pub tray_error: Option<String>,
    pub monitor: MonitorStatusDto,
    pub float: FloatStateDto,
    pub update: UpdateStateDto,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CredentialStatusDto {
    pub phase: CredentialPhase,
    pub available: bool,
    pub error: Option<AppError>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MonitorStatusDto {
    pub enabled: bool,
    pub interval_secs: u64,
    pub loading: bool,
    pub last_fetch_ms: Option<i64>,
    pub error: Option<AppError>,
    pub notification_error: Option<AppError>,
}

/// Latest usage snapshot returned by `get_usage` and emitted on quota events.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageDto {
    pub report: Option<UsageReport>,
    pub loading: bool,
    pub error: Option<AppError>,
    pub last_success_ms: Option<i64>,
}

/// Latest workspace token-usage snapshot returned by `get_token_usage` and
/// emitted on `token://state`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenUsageDto {
    pub report: Option<TokenUsageReport>,
    pub daily: Vec<TokenUsageDay>,
    pub period: Option<TokenUsagePeriod>,
    pub loading: bool,
    pub error: Option<AppError>,
    pub last_success_ms: Option<i64>,
}

/// On-demand Go overview snapshot returned by `get_go_overview` and emitted on
/// `go://overview`. Each data source has its own error so the page can render
/// a partial result (for example, status + activity without billing credit).
///
/// `history` is the locally accumulated daily usage that backs the year
/// heatmap. It is not an error source: it is read from the persisted store and
/// covers at most `HISTORY_DAYS` days, newest last.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GoOverviewDto {
    pub status: Option<GoStatusReport>,
    pub activity: Option<GoActivityReport>,
    pub history: Vec<GoActivityDay>,
    pub billing: Option<BillingReport>,
    pub status_error: Option<AppError>,
    pub activity_error: Option<AppError>,
    pub billing_error: Option<AppError>,
    pub loading: bool,
    pub last_success_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfoDto {
    pub version: String,
    pub tag: String,
    pub release_notes_url: String,
    pub body: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgressDto {
    pub downloaded: u64,
    pub total: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStateDto {
    pub status: UpdateStatus,
    pub available: Option<UpdateInfoDto>,
    pub downloaded_version: Option<String>,
    pub progress: Option<UpdateProgressDto>,
    pub error: Option<AppError>,
    pub last_checked_ms: Option<i64>,
    pub banner_dismissed: bool,
}

impl AppState {
    /// Builds the current update snapshot for IPC/events (no plugin objects).
    pub fn update_dto(&self) -> UpdateStateDto {
        let updater = self.updater.lock().expect("updater mutex");
        UpdateStateDto {
            status: updater.status,
            available: updater.available.as_ref().map(|update| UpdateInfoDto {
                version: update.version.clone(),
                tag: format!("v{}", update.version),
                release_notes_url: format!(
                    "{}/releases/tag/v{}",
                    env!("CARGO_PKG_REPOSITORY"),
                    update.version
                ),
                body: update.body.clone(),
            }),
            downloaded_version: updater.downloaded_version.clone(),
            progress: updater
                .progress
                .map(|(downloaded, total)| UpdateProgressDto { downloaded, total }),
            error: updater.error.clone(),
            last_checked_ms: updater.last_checked_ms,
            banner_dismissed: updater.banner_dismissed,
        }
    }

    /// Builds the current usage snapshot for IPC/events.
    pub fn usage_dto(&self) -> UsageDto {
        let usage = self.usage.lock().expect("usage mutex");
        UsageDto {
            report: usage.report.clone(),
            loading: usage.loading,
            error: usage.error.clone(),
            last_success_ms: usage.last_success_ms,
        }
    }

    /// Builds the current token-usage snapshot for IPC/events.
    pub fn token_usage_dto(&self) -> TokenUsageDto {
        let token = self.token_usage.lock().expect("token usage mutex");
        TokenUsageDto {
            report: token.report.clone(),
            daily: token.daily.clone(),
            period: token.period.clone(),
            loading: token.loading,
            error: token.error.clone(),
            last_success_ms: token.last_success_ms,
        }
    }

    /// Clears the token-usage state and invalidates any in-flight response.
    ///
    /// The generation bump is what protects a new key from being overwritten by
    /// a request that was started with the previous key.
    pub fn reset_token_usage(&self) {
        let mut token = self.token_usage.lock().expect("token usage mutex");
        let generation = token.generation.wrapping_add(1);
        *token = TokenUsageState {
            generation,
            ..TokenUsageState::default()
        };
    }

    /// Builds the current Go overview snapshot for IPC/events.
    ///
    /// The `go_overview` and `go_history` guards are taken in separate
    /// statements so the two mutexes are never held together (lock ordering).
    pub fn go_overview_dto(&self) -> GoOverviewDto {
        let (
            status,
            activity,
            billing,
            status_error,
            activity_error,
            billing_error,
            loading,
            last_success_ms,
        ) = {
            let go = self.go_overview.lock().expect("go overview mutex");
            (
                go.status.clone(),
                go.activity.clone(),
                go.billing.clone(),
                go.status_error.clone(),
                go.activity_error.clone(),
                go.billing_error.clone(),
                go.loading,
                go.last_success_ms,
            )
        };
        let history = self.go_history.lock().expect("go history mutex").entries();
        GoOverviewDto {
            status,
            activity,
            history,
            billing,
            status_error,
            activity_error,
            billing_error,
            loading,
            last_success_ms,
        }
    }

    /// Loads the persisted Go history once during startup.
    ///
    /// Runs before any Go fetch, so it can replace the detached default store
    /// without losing recorded days. The file is read *before* the mutex is
    /// taken: `go_history` is a leaf resource and no IO happens while locked.
    pub fn load_go_history(&self) {
        let loaded = GoHistory::load_default();
        let mut history = self.go_history.lock().expect("go history mutex");
        *history = loaded;
    }

    /// Merges daily rows into the persisted history and rewrites it.
    ///
    /// The guard is dropped before the file write: the store clones its small
    /// snapshot and saves it on the caller's thread. A write failure is logged
    /// inside the store and retried on the next successful activity fetch.
    pub fn record_go_history(&self, days: &[GoActivityDay]) {
        if days.is_empty() {
            return;
        }
        let snapshot = {
            let mut history = self.go_history.lock().expect("go history mutex");
            history.record(days, chrono::Utc::now().date_naive());
            history.clone()
        };
        snapshot.save();
    }

    /// Clears the Go overview state and invalidates any in-flight response.
    pub fn reset_go_overview(&self) {
        let mut go = self.go_overview.lock().expect("go overview mutex");
        let generation = go.generation.wrapping_add(1);
        *go = GoOverviewState {
            generation,
            ..GoOverviewState::default()
        };
    }

    /// Builds the current monitor snapshot for IPC/events.
    pub fn monitor_dto(&self) -> MonitorStatusDto {
        let monitor = self.monitor.lock().expect("monitor mutex");
        MonitorStatusDto {
            enabled: monitor.enabled,
            interval_secs: monitor.interval_secs,
            loading: monitor.loading,
            last_fetch_ms: monitor.last_fetch_ms,
            error: monitor.error.clone(),
            notification_error: monitor.notification_error.clone(),
        }
    }

    /// Builds the current floating-window snapshot for IPC/events.
    ///
    /// The config lock is taken first and released (statement temporary)
    /// before the floating lock, so the two guards are never held together
    /// (lock-ordering rules on `AppState`).
    pub fn float_dto(&self) -> FloatStateDto {
        let configured = self.config.lock().expect("config mutex").float_mode;
        let floating = self.floating.lock().expect("float mutex");
        floating.snapshot(configured)
    }

    /// Builds the boot-critical snapshot: config load state + credentials.
    ///
    /// Touches only the credentials mutex (through `configured()` and
    /// `credentials`), the config mutex and the config-error rwlock — never
    /// tray / monitor / float / updater state. Each phase is traced so a
    /// wedge is identifiable from the logs instead of guessed.
    pub fn boot_dto(&self) -> BootStatusDto {
        let started = std::time::Instant::now();
        let configured = self.configured();
        tracing::debug!(
            elapsed_ms = started.elapsed().as_millis() as u64,
            "snapshot: configured"
        );
        let credentials = self.credentials.lock().expect("credential mutex");
        tracing::debug!(
            elapsed_ms = started.elapsed().as_millis() as u64,
            "snapshot: credentials"
        );
        let dto = BootStatusDto {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            configured,
            config_loaded: self.config_loaded.load(Ordering::SeqCst),
            config_error: self
                .config_error
                .read()
                .expect("config error rwlock")
                .clone(),
            credentials: CredentialStatusDto {
                phase: credentials.phase,
                available: credentials.available,
                error: credentials.error.clone(),
            },
        };
        tracing::debug!(
            elapsed_ms = started.elapsed().as_millis() as u64,
            "boot snapshot complete"
        );
        dto
    }

    /// Builds the full application status snapshot.
    pub fn status_dto(&self) -> AppStatusDto {
        let started = std::time::Instant::now();
        // `configured()` acquires the credentials mutex itself; it must run
        // before we take that mutex here (std Mutex is not reentrant).
        let configured = self.configured();
        tracing::debug!(
            elapsed_ms = started.elapsed().as_millis() as u64,
            "status snapshot: configured"
        );
        let credentials = self.credentials.lock().expect("credential mutex");
        tracing::debug!(
            elapsed_ms = started.elapsed().as_millis() as u64,
            "status snapshot: credentials"
        );
        let dto = AppStatusDto {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            configured,
            config_loaded: self.config_loaded.load(Ordering::SeqCst),
            config_error: self
                .config_error
                .read()
                .expect("config error rwlock")
                .clone(),
            credentials: CredentialStatusDto {
                phase: credentials.phase,
                available: credentials.available,
                error: credentials.error.clone(),
            },
            tray_available: self.tray.lock().expect("tray mutex").is_some(),
            tray_error: self.tray_error.read().expect("tray error rwlock").clone(),
            monitor: self.monitor_dto(),
            float: self.float_dto(),
            update: self.update_dto(),
        };
        tracing::debug!(
            elapsed_ms = started.elapsed().as_millis() as u64,
            "status snapshot complete"
        );
        dto
    }
}
