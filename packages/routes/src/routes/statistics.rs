//! `/api/statistics`: how fast, costly, and reliable the caller's answers were
//! (`StatisticsService`).

use axum::extract::State;
use copilot_contracts::{
    AnswerTotals, DetailsResponse, ErrorResponse, FullChat, StatisticsLine, StatisticsQuery,
    StatisticsResponse, ToolCallTotals,
};
use copilot_core::Statistics;
use copilot_middleware::HttpError;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::config::AppState;
use crate::helpers::caller::Caller;
use crate::routes::path::Params;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(get))
}

fn totals(totals: &copilot_core::AnswerTotals) -> AnswerTotals {
    AnswerTotals {
        answers: totals.answers,
        failed: totals.failed,
        average_ms: totals.average_ms(),
        slowest_ms: totals.slowest_ms,
        input_tokens: totals.input_tokens,
        output_tokens: totals.output_tokens,
        cost: totals.cost,
    }
}

fn lines(lines: Vec<copilot_core::StatisticsLine>) -> Vec<StatisticsLine> {
    let line = |line: copilot_core::StatisticsLine| StatisticsLine {
        name: line.name,
        totals: totals(&line.totals),
    };
    lines.into_iter().map(line).collect()
}

fn response(statistics: Statistics) -> StatisticsResponse {
    let tool = |tool: copilot_core::ToolCalls| ToolCallTotals {
        name: tool.name,
        calls: tool.calls,
        failed: tool.failed,
    };
    let chat = |chat: copilot_core::FullChat| FullChat {
        id: chat.id.uuid(),
        title: chat.title,
        tokens: chat.tokens,
        context_window: chat.window,
    };
    StatisticsResponse {
        all: totals(&statistics.all),
        models: lines(statistics.models),
        projects: lines(statistics.projects),
        specialists: lines(statistics.specialists),
        tools: statistics.tools.into_iter().map(tool).collect(),
        full_chats: statistics.full_chats.into_iter().map(chat).collect(),
    }
}

#[utoipa::path(
    get,
    path = "/statistics",
    operation_id = "statistics_get",
    tag = "statistics",
    security(("bearerAuth" = [])),
    params(StatisticsQuery),
    responses(
        (status = OK, description = "Sums over the caller's answers of these days", body = DetailsResponse<StatisticsResponse>),
        (status = BAD_REQUEST, description = "The days are out of range", body = ErrorResponse)
    )
)]
pub async fn get(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Params(query): Params<StatisticsQuery>,
) -> Result<axum::Json<DetailsResponse<StatisticsResponse>>, HttpError> {
    let statistics = state.statistics.get(&caller, query.days).await?;
    let data = response(statistics);
    Ok(axum::Json(DetailsResponse { data }))
}

#[cfg(test)]
mod tests {
    use axum::http::{Method, StatusCode};
    use copilot_database::DbPool;
    use serde_json::{Value, json};

    use crate::helpers::testing::{live_app, register, request, send};

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn a_new_account_has_no_numbers_and_the_days_have_a_range(pool: DbPool) {
        let app = live_app(pool).await;
        let alice = register(&app, "alice").await;
        let call = async |days: &str| {
            let uri = format!("/api/statistics?days={days}");
            send(app.clone(), request(Method::GET, &uri, Some(&alice), None)).await
        };
        let empty = call("30").await;
        assert_eq!(empty.status, StatusCode::OK);
        assert_eq!(empty.body["data"]["all"]["answers"], 0);
        assert_eq!(empty.body["data"]["all"]["averageMs"], Value::Null);
        assert_eq!(empty.body["data"]["fullChats"], json!([]));
        for days in ["0", "366", "x"] {
            assert_eq!(call(days).await.status, StatusCode::BAD_REQUEST, "{days}");
        }
    }
}
