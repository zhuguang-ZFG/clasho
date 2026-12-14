use crate::chipdeck::ChipDeckCandidateReport;

#[tauri::command]
pub async fn check_chipdeck_candidate(
    executable_path: String,
) -> Result<ChipDeckCandidateReport, String> {
    crate::chipdeck::check_chipdeck_candidate(executable_path).await
}
