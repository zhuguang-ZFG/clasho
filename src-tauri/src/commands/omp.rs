use super::run_db_task;
use crate::error::AppError;
use crate::services::pi_state::PiCurrentState;
use crate::store::AppState;
use tauri::State;

/// Explicit providers in models.yml, plus the provider/model in `modelRoles.default` (which may
/// name a built-in provider with no explicit node). Same shape as Pi's state.
fn current_state(state: &AppState) -> Result<PiCurrentState, AppError> {
    let _guard = futures::executor::block_on(state.proxy_service.lock_switch_for_app("omp"));
    let enabled_provider_ids = crate::omp_config::get_providers()?.into_keys().collect();
    let defaults = crate::omp_config::read_default_model().unwrap_or_else(|error| {
        log::warn!("Failed to read Oh My Pi default model: {error}");
        Default::default()
    });
    Ok(PiCurrentState {
        enabled_provider_ids,
        default_provider_id: defaults.provider_id,
        default_model_id: defaults.model_id,
    })
}

#[tauri::command]
pub(crate) async fn get_omp_current_state(
    state: State<'_, AppState>,
) -> Result<PiCurrentState, String> {
    run_db_task(&state, |state| {
        current_state(state).map_err(|error| error.to_string())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::Database;
    use crate::omp_config::test_support::TestAgentDir;
    use serial_test::serial;
    use std::fs;
    use std::sync::Arc;

    fn write(models: &str, settings: &str) {
        let dir = crate::omp_config::get_omp_agent_dir().unwrap();
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("models.yml"), models).unwrap();
        fs::write(dir.join("config.yml"), settings).unwrap();
    }

    #[test]
    #[serial]
    fn state_exposes_explicit_providers_and_tolerates_builtin_default() {
        let _agent = TestAgentDir::new();
        let state = AppState::new(Arc::new(Database::memory().unwrap()));
        write(
            "providers:\n  managed:\n    baseUrl: https://api.example.com/v1\n    api: openai-completions\n    models:\n      - id: model-a\n  native:\n    baseUrl: https://native.example\n",
            "modelRoles:\n  default: managed/model-a\n",
        );
        let current = current_state(&state).unwrap();
        assert_eq!(current.enabled_provider_ids, vec!["managed", "native"]);
        assert_eq!(current.default_provider_id.as_deref(), Some("managed"));
        assert_eq!(current.default_model_id.as_deref(), Some("model-a"));

        write("providers: {}\n", "modelRoles:\n  default: openai/gpt-4o\n");
        let builtin = current_state(&state).unwrap();
        assert!(builtin.enabled_provider_ids.is_empty());
        assert_eq!(builtin.default_provider_id.as_deref(), Some("openai"));
        assert_eq!(builtin.default_model_id.as_deref(), Some("gpt-4o"));
    }

    #[test]
    #[serial]
    fn default_model_readback_preserves_slashes_and_handles_missing_or_invalid_settings() {
        let _agent = TestAgentDir::new();
        let state = AppState::new(Arc::new(Database::memory().unwrap()));
        let settings_path = crate::omp_config::get_omp_agent_dir()
            .unwrap()
            .join("config.yml");
        let absent = current_state(&state).unwrap();
        assert_eq!(absent.default_provider_id, None);
        assert_eq!(absent.default_model_id, None);
        assert!(!settings_path.exists(), "readback must not create settings");

        let models = "providers:\n  custom:\n    baseUrl: https://api.example.com/v1\n";
        for (settings, provider, model) in [
            (
                "modelRoles:\n  default: builtin/org/model/v2\n",
                Some("builtin"),
                Some("org/model/v2"),
            ),
            ("modelRoles:\n  default: builtin\n", Some("builtin"), None),
            ("modelRoles:\n  default: builtin/\n", Some("builtin"), None),
            ("modelRoles:\n  default: /model\n", None, None),
            ("modelRoles:\n  default: 42\n", None, None),
            ("modelRoles:\n  default: ''\n", None, None),
            ("modelRoles:\n  plan: builtin/other\n", None, None),
            ("{}\n", None, None),
            ("[invalid-root]\n", None, None),
            ("modelRoles: [broken\n", None, None),
        ] {
            write(models, settings);
            let current = current_state(&state).unwrap();
            assert_eq!(current.enabled_provider_ids, vec!["custom"], "{settings}");
            assert_eq!(
                current.default_provider_id.as_deref(),
                provider,
                "{settings}"
            );
            assert_eq!(current.default_model_id.as_deref(), model, "{settings}");
            assert_eq!(fs::read_to_string(&settings_path).unwrap(), settings);
        }
    }
}
