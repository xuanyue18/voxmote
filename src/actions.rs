//! Decoupled action execution strategy (`ActionRunner`) for remote button bindings.

use anyhow::Result;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use tokio::process::Command;
use tracing::{debug, info, warn};

use crate::config::{Action, MacroStep, VoiceMode};
use crate::niri::run_niri_action;
use crate::state::{now_ms, ActionLogEntry, AppState, LiveEvent, VoiceTriggerSignal};
use crate::uinput_emitter::UinputEmitter;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Extensible execution backend for remote button actions.
pub trait ActionRunner: Send + Sync {
    fn run_shortcut<'a>(&'a self, keys: &'a str) -> BoxFuture<'a, Result<()>>;
    fn run_macro<'a>(&'a self, steps: &'a [MacroStep]) -> BoxFuture<'a, Result<()>>;
    fn run_niri<'a>(&'a self, command: &'a str) -> BoxFuture<'a, Result<()>>;
    fn run_shell<'a>(&'a self, command: &'a str) -> BoxFuture<'a, Result<()>>;
    fn trigger_voice<'a>(&'a self, mode: Option<VoiceMode>) -> BoxFuture<'a, Result<()>>;
}

/// Default desktop runner backed by `/dev/uinput`, Niri IPC, WeTypeX voice coordinator, and `sh`.
pub struct DesktopActionRunner {
    state: Arc<AppState>,
    emitter: Arc<UinputEmitter>,
}

impl DesktopActionRunner {
    pub fn new(state: Arc<AppState>, emitter: Arc<UinputEmitter>) -> Self {
        Self { state, emitter }
    }
}

impl ActionRunner for DesktopActionRunner {
    fn run_shortcut<'a>(&'a self, keys: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move { self.emitter.tap_shortcut(keys).await })
    }

    fn run_macro<'a>(&'a self, steps: &'a [MacroStep]) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move { self.emitter.execute_macro(steps).await })
    }

    fn run_niri<'a>(&'a self, command: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move { run_niri_action(command).await })
    }

    fn run_shell<'a>(&'a self, command: &'a str) -> BoxFuture<'a, Result<()>> {
        let cmd_str = command.to_string();
        Box::pin(async move {
            tokio::spawn(async move {
                match Command::new("sh").args(["-c", &cmd_str]).status().await {
                    Ok(st) if st.success() => debug!(cmd = %cmd_str, "Shell 动作执行完成"),
                    Ok(st) => {
                        warn!(cmd = %cmd_str, code = ?st.code(), "Shell 动作返回非零退出码")
                    }
                    Err(e) => warn!(cmd = %cmd_str, "执行 Shell 动作失败: {e}"),
                }
            });
            Ok(())
        })
    }

    fn trigger_voice<'a>(&'a self, mode: Option<VoiceMode>) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let _ = self
                .state
                .voice_tx
                .try_send(VoiceTriggerSignal::ButtonVoiceTapped { mode });
            Ok(())
        })
    }
}

/// Format a concise human-readable summary of an `Action`.
pub fn summarize_action(action: &Action) -> String {
    match action {
        Action::None => "禁用".into(),
        Action::VoiceInput { mode } => match mode {
            Some(VoiceMode::Hold) => "语音 (按住)".into(),
            Some(VoiceMode::Toggle) => "语音 (切换)".into(),
            None => "语音输入".into(),
        },
        Action::Shortcut { keys } => keys.clone(),
        Action::Macro { steps } => format!("宏 ({} 步)", steps.len()),
        Action::Niri { command } => format!("Niri: {command}"),
        Action::Shell { command } => format!("Shell: {command}"),
    }
}

/// Dispatch an `Action` against any `ActionRunner`.
pub async fn dispatch_action(runner: &dyn ActionRunner, action: &Action) -> Result<bool> {
    match action {
        Action::None => return Ok(false),
        Action::VoiceInput { mode } => runner.trigger_voice(*mode).await?,
        Action::Shortcut { keys } => runner.run_shortcut(keys).await?,
        Action::Macro { steps } => runner.run_macro(steps).await?,
        Action::Niri { command } => runner.run_niri(command).await?,
        Action::Shell { command } => runner.run_shell(command).await?,
    }
    Ok(true)
}

/// Execute an action on the live desktop runner and record the action log entry.
pub async fn execute_action(
    state: &Arc<AppState>,
    emitter: &Arc<UinputEmitter>,
    source: &str,
    button_id: &str,
    trigger: &str,
    profile_id: &str,
    action: &Action,
) -> Result<()> {
    let runner = DesktopActionRunner::new(state.clone(), emitter.clone());
    match dispatch_action(&runner, action).await {
        Ok(false) => return Ok(()),
        Ok(true) => {}
        Err(e) => {
            let summary = format!("执行失败 ({}): {e}", summarize_action(action));
            state
                .push_action_log(ActionLogEntry {
                    timestamp_ms: now_ms(),
                    source: source.into(),
                    button_id: button_id.into(),
                    trigger: format!("{trigger}_error"),
                    profile_id: profile_id.into(),
                    summary,
                })
                .await;
            state.emit(LiveEvent::StatusChanged);
            return Err(e);
        }
    }

    let summary = summarize_action(action);
    info!(
        source,
        button = button_id,
        trigger,
        profile = profile_id,
        action = %summary,
        "执行遥控器动作"
    );

    state
        .push_action_log(ActionLogEntry {
            timestamp_ms: now_ms(),
            source: source.into(),
            button_id: button_id.into(),
            trigger: trigger.into(),
            profile_id: profile_id.into(),
            summary,
        })
        .await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct MockRunner {
        calls: Mutex<Vec<String>>,
    }

    impl ActionRunner for MockRunner {
        fn run_shortcut<'a>(&'a self, keys: &'a str) -> BoxFuture<'a, Result<()>> {
            self.calls.lock().unwrap().push(format!("shortcut:{keys}"));
            Box::pin(async { Ok(()) })
        }
        fn run_macro<'a>(&'a self, steps: &'a [MacroStep]) -> BoxFuture<'a, Result<()>> {
            self.calls.lock().unwrap().push(format!("macro:{}", steps.len()));
            Box::pin(async { Ok(()) })
        }
        fn run_niri<'a>(&'a self, command: &'a str) -> BoxFuture<'a, Result<()>> {
            self.calls.lock().unwrap().push(format!("niri:{command}"));
            Box::pin(async { Ok(()) })
        }
        fn run_shell<'a>(&'a self, command: &'a str) -> BoxFuture<'a, Result<()>> {
            self.calls.lock().unwrap().push(format!("shell:{command}"));
            Box::pin(async { Ok(()) })
        }
        fn trigger_voice<'a>(&'a self, mode: Option<VoiceMode>) -> BoxFuture<'a, Result<()>> {
            self.calls.lock().unwrap().push(format!("voice:{mode:?}"));
            Box::pin(async { Ok(()) })
        }
    }

    #[tokio::test]
    async fn test_dispatch_action_routes_every_variant() {
        let runner = MockRunner::default();
        assert!(!dispatch_action(&runner, &Action::None).await.unwrap());
        assert!(dispatch_action(&runner, &Action::Shortcut { keys: "Ctrl+C".into() }).await.unwrap());
        assert!(dispatch_action(&runner, &Action::Niri { command: "toggle-overview".into() }).await.unwrap());
        assert!(dispatch_action(&runner, &Action::Shell { command: "echo hi".into() }).await.unwrap());
        assert!(dispatch_action(&runner, &Action::VoiceInput { mode: Some(VoiceMode::Hold) }).await.unwrap());
        assert!(dispatch_action(
            &runner,
            &Action::Macro {
                steps: vec![MacroStep::Shortcut { keys: "Enter".into() }]
            }
        )
        .await
        .unwrap());

        let calls = runner.calls.lock().unwrap().clone();
        assert_eq!(
            calls,
            vec![
                "shortcut:Ctrl+C",
                "niri:toggle-overview",
                "shell:echo hi",
                "voice:Some(Hold)",
                "macro:1"
            ]
        );
    }
}
