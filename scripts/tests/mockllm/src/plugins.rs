//! `/plugins`: a plugin marketplace that lists its own folder, which is a repository with one
//! plugin of each type. The MCP plugin is this server's `/mcp`.

use axum::Json;
use axum::extract::Path;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::json;

pub async fn file(Path(file): Path<String>, headers: HeaderMap) -> Response {
    let host = headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok())
        .unwrap_or_default();
    let base = format!("http://{host}");
    match file.as_str() {
        "marketplace.json" => Json(json!({
            "schemaVersion": 1,
            "name": "Fake marketplace",
            "repositories": [
                { "url": format!("{base}/plugins") },
                { "url": format!("{base}/plugins/missing") },
            ],
        }))
        .into_response(),
        "copilot-plugins.json" => Json(json!({
            "schemaVersion": 1,
            "name": "Fake plugins",
            "plugins": [
                { "id": "tea", "type": "skill", "name": "tea", "path": "tea.md",
                  "description": "How to make tea." },
                { "id": "brief", "type": "rule", "name": "Brief", "path": "brief.md",
                  "description": "Short answers." },
                { "id": "trip", "type": "workflow", "name": "trip", "path": "trip.md",
                  "description": "Plans a trip." },
                { "id": "echo", "type": "mcp", "name": "Plugin tools",
                  "url": format!("{base}/mcp"), "description": "The fake tools." },
            ],
        }))
        .into_response(),
        "tea.md" => "Boil the water first.".into_response(),
        "brief.md" => "Answer in one sentence.".into_response(),
        "trip.md" => "1. Ask where to.\n2. Ask when.".into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}
