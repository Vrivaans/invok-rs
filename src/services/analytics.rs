use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use sqlx::{FromRow, PgPool};

use crate::error::AppError;
use crate::util::csv::format_row;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalyticsSummaryResponse {
    pub total_executions: i64,
    pub successful_executions: i64,
    pub success_rate_percentage: f64,
    pub average_latency_ms: f64,
    pub total_raw_chars: i64,
    pub total_toon_chars: i64,
    pub saved_chars: i64,
    pub toon_savings_percentage: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolExecutionLogResponse {
    pub id: i64,
    pub tool_name: String,
    pub session_id: Option<String>,
    pub request_payload: Option<String>,
    pub response_payload: Option<String>,
    pub toon_response_payload: Option<String>,
    pub raw_response_size: Option<i32>,
    pub toon_response_size: Option<i32>,
    pub execution_time_ms: Option<i64>,
    pub success: bool,
    pub error_message: Option<String>,
    pub executed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageResponse<T> {
    pub content: Vec<T>,
    pub total_elements: i64,
    pub total_pages: i64,
    pub size: i64,
    pub number: i64,
    pub number_of_elements: usize,
    pub first: bool,
    pub last: bool,
    pub empty: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteExecutionLogsResponse {
    pub deleted: i64,
    pub message: String,
}

#[derive(Debug, FromRow)]
struct LogRow {
    id: i64,
    tool_code: Option<String>,
    tool_name: Option<String>,
    session_id: Option<String>,
    request_payload: Option<String>,
    response_payload: Option<String>,
    toon_response_payload: Option<String>,
    raw_response_size: Option<i32>,
    toon_response_size: Option<i32>,
    execution_time_ms: Option<i64>,
    success: bool,
    error_message: Option<String>,
    executed_at: Option<DateTime<Utc>>,
}

#[derive(Clone)]
pub struct AnalyticsService {
    db: PgPool,
}

impl AnalyticsService {
    pub fn new(db: PgPool) -> Self {
        Self { db }
    }

    pub async fn get_summary(
        &self,
        tenant_id: &str,
        days: i64,
    ) -> Result<AnalyticsSummaryResponse, AppError> {
        let from_date = Utc::now() - Duration::days(days);

        let total_executions: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM tool_execution_logs WHERE tenant_id = $1 AND executed_at > $2",
        )
        .bind(tenant_id)
        .bind(from_date)
        .fetch_one(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        if total_executions == 0 {
            return Ok(AnalyticsSummaryResponse {
                total_executions: 0,
                successful_executions: 0,
                success_rate_percentage: 0.0,
                average_latency_ms: 0.0,
                total_raw_chars: 0,
                total_toon_chars: 0,
                saved_chars: 0,
                toon_savings_percentage: 0.0,
            });
        }

        let successful_executions: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM tool_execution_logs WHERE tenant_id = $1 AND success = TRUE AND executed_at > $2",
        )
        .bind(tenant_id)
        .bind(from_date)
        .fetch_one(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        let avg_latency: Option<f64> = sqlx::query_scalar(
            "SELECT AVG(execution_time_ms)::DOUBLE PRECISION FROM tool_execution_logs WHERE tenant_id = $1 AND executed_at > $2",
        )
        .bind(tenant_id)
        .bind(from_date)
        .fetch_one(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        let total_raw_chars: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(raw_response_size), 0)::BIGINT FROM tool_execution_logs WHERE tenant_id = $1 AND executed_at > $2 AND raw_response_size IS NOT NULL AND toon_response_size IS NOT NULL",
        )
        .bind(tenant_id)
        .bind(from_date)
        .fetch_one(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        let total_toon_chars: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(toon_response_size), 0)::BIGINT FROM tool_execution_logs WHERE tenant_id = $1 AND executed_at > $2 AND raw_response_size IS NOT NULL AND toon_response_size IS NOT NULL",
        )
        .bind(tenant_id)
        .bind(from_date)
        .fetch_one(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        let success_rate_percentage =
            (successful_executions as f64 / total_executions as f64) * 100.0;
        let saved_chars = (total_raw_chars - total_toon_chars).max(0);
        let toon_savings_percentage = if total_raw_chars > 0 {
            (saved_chars as f64 / total_raw_chars as f64) * 100.0
        } else {
            0.0
        };

        Ok(AnalyticsSummaryResponse {
            total_executions,
            successful_executions,
            success_rate_percentage,
            average_latency_ms: avg_latency.unwrap_or(0.0),
            total_raw_chars,
            total_toon_chars,
            saved_chars,
            toon_savings_percentage,
        })
    }

    pub async fn get_logs(
        &self,
        tenant_id: &str,
        page: i64,
        size: i64,
    ) -> Result<PageResponse<ToolExecutionLogResponse>, AppError> {
        let safe_page = page.max(0);
        let safe_size = size.clamp(1, 200);
        let offset = safe_page * safe_size;

        let total_elements: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM tool_execution_logs WHERE tenant_id = $1")
                .bind(tenant_id)
                .fetch_one(&self.db)
                .await
                .map_err(AppError::from_sqlx)?;

        let rows = sqlx::query_as::<_, LogRow>(
            r#"
            SELECT id, tool_code, tool_name, session_id, request_payload, response_payload,
                   toon_response_payload, raw_response_size, toon_response_size,
                   execution_time_ms, success, error_message, executed_at
            FROM tool_execution_logs
            WHERE tenant_id = $1
            ORDER BY executed_at DESC NULLS LAST, id DESC
            LIMIT $2 OFFSET $3
            "#,
        )
        .bind(tenant_id)
        .bind(safe_size)
        .bind(offset)
        .fetch_all(&self.db)
        .await
        .map_err(AppError::from_sqlx)?;

        let content: Vec<ToolExecutionLogResponse> = rows
            .into_iter()
            .map(|r| ToolExecutionLogResponse {
                id: r.id,
                tool_name: r.tool_name.unwrap_or_else(|| "Unknown Tool".to_string()),
                session_id: r.session_id,
                request_payload: r.request_payload,
                response_payload: r.response_payload,
                toon_response_payload: r.toon_response_payload,
                raw_response_size: r.raw_response_size,
                toon_response_size: r.toon_response_size,
                execution_time_ms: r.execution_time_ms,
                success: r.success,
                error_message: r.error_message,
                executed_at: r.executed_at,
            })
            .collect();

        let total_pages = if total_elements == 0 {
            0
        } else {
            (total_elements + safe_size - 1) / safe_size
        };
        let number_of_elements = content.len();
        let first = safe_page == 0;
        let last = total_pages == 0 || safe_page + 1 >= total_pages;
        let empty = content.is_empty();

        Ok(PageResponse {
            content,
            total_elements,
            total_pages,
            size: safe_size,
            number: safe_page,
            number_of_elements,
            first,
            last,
            empty,
        })
    }

    pub async fn export_logs_csv(&self, tenant_id: &str) -> Result<String, AppError> {
        let mut csv = String::from(
            "id,executed_at,tool_code,tool_name,session_id,success,execution_time_ms,error_message,request_payload,response_payload\n",
        );

        let mut cursor = 0i64;
        loop {
            let rows = sqlx::query_as::<_, LogRow>(
                r#"
                SELECT id, tool_code, tool_name, session_id, request_payload, response_payload,
                       toon_response_payload, raw_response_size, toon_response_size,
                       execution_time_ms, success, error_message, executed_at
                FROM tool_execution_logs
                WHERE tenant_id = $1 AND id > $2
                ORDER BY id ASC
                LIMIT 500
                "#,
            )
            .bind(tenant_id)
            .bind(cursor)
            .fetch_all(&self.db)
            .await
            .map_err(AppError::from_sqlx)?;

            let count = rows.len();
            if count == 0 {
                break;
            }

            for r in rows {
                cursor = r.id;
                let id_str = r.id.to_string();
                let exec_at = r.executed_at.map(|d| d.to_rfc3339());
                let success_str = if r.success { "true" } else { "false" };
                let latency_str = r.execution_time_ms.map(|ms| ms.to_string());

                let line = format_row([
                    Some(id_str.as_str()),
                    exec_at.as_deref(),
                    r.tool_code.as_deref(),
                    r.tool_name.as_deref(),
                    r.session_id.as_deref(),
                    Some(success_str),
                    latency_str.as_deref(),
                    r.error_message.as_deref(),
                    r.request_payload.as_deref(),
                    r.response_payload.as_deref(),
                ]);
                csv.push_str(&line);
            }

            if count < 500 {
                break;
            }
        }

        Ok(csv)
    }

    pub async fn delete_all_logs(
        &self,
        tenant_id: &str,
    ) -> Result<DeleteExecutionLogsResponse, AppError> {
        let res = sqlx::query("DELETE FROM tool_execution_logs WHERE tenant_id = $1")
            .bind(tenant_id)
            .execute(&self.db)
            .await
            .map_err(AppError::from_sqlx)?;

        let deleted = res.rows_affected() as i64;
        Ok(DeleteExecutionLogsResponse {
            deleted,
            message: format!(
                "All execution logs were permanently deleted. {deleted} rows removed."
            ),
        })
    }

    pub async fn cleanup_old_logs(&self, retention_days: i64) -> u64 {
        if retention_days <= 0 {
            return 0;
        }
        let cutoff = Utc::now() - Duration::days(retention_days);
        match sqlx::query("DELETE FROM tool_execution_logs WHERE executed_at < $1")
            .bind(cutoff)
            .execute(&self.db)
            .await
        {
            Ok(res) => {
                let count = res.rows_affected();
                if count > 0 {
                    tracing::info!(
                        deleted = count,
                        retention_days = retention_days,
                        "Cleaned up expired execution logs"
                    );
                }
                count
            }
            Err(err) => {
                tracing::error!(error = %err, "Failed cleaning up old execution logs");
                0
            }
        }
    }
}
