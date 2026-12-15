use sqlx::PgPool;
use tokio::sync::mpsc;

use crate::db::models::NewToolExecutionLog;

#[derive(Clone)]
pub struct LogBatchProcessor {
    tx: mpsc::Sender<NewToolExecutionLog>,
}

impl LogBatchProcessor {
    pub fn spawn(db: PgPool) -> (Self, tokio::sync::oneshot::Sender<()>) {
        let (tx, mut rx) = mpsc::channel::<NewToolExecutionLog>(2048);
        let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();

        tokio::spawn(async move {
            let mut buffer: Vec<NewToolExecutionLog> = Vec::with_capacity(64);
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(2));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

            loop {
                tokio::select! {
                    maybe_log = rx.recv() => {
                        match maybe_log {
                            Some(item) => {
                                buffer.push(item);
                                if buffer.len() >= 64 {
                                    flush_batch(&db, &mut buffer).await;
                                }
                            }
                            None => {
                                flush_batch(&db, &mut buffer).await;
                                break;
                            }
                        }
                    }
                    _ = interval.tick() => {
                        if !buffer.is_empty() {
                            flush_batch(&db, &mut buffer).await;
                        }
                    }
                    _ = &mut shutdown_rx => {
                        while let Ok(item) = rx.try_recv() {
                            buffer.push(item);
                        }
                        flush_batch(&db, &mut buffer).await;
                        break;
                    }
                }
            }
        });

        (Self { tx }, shutdown_tx)
    }

    pub fn enqueue(&self, log: NewToolExecutionLog) {
        if let Err(err) = self.tx.try_send(log) {
            tracing::warn!(error = %err, "ToolExecutionLog batch queue full or closed; dropping log");
        }
    }
}

async fn flush_batch(db: &PgPool, buffer: &mut Vec<NewToolExecutionLog>) {
    if buffer.is_empty() {
        return;
    }
    let items: Vec<NewToolExecutionLog> = std::mem::take(buffer);
    let count = items.len();

    let mut tx = match db.begin().await {
        Ok(tx) => tx,
        Err(e) => {
            tracing::warn!(error = %e, count = count, "Failed starting tx for log batch flush");
            return;
        }
    };

    for item in items {
        if let Err(e) = sqlx::query(
            r#"
            INSERT INTO tool_execution_logs (
                tenant_id, enabled, created_at, updated_at,
                api_tool_id, tool_code, tool_name, session_id,
                request_payload, response_payload, execution_time_ms,
                success, error_message, system_tool_name,
                toon_response_payload, raw_response_size, toon_response_size, executed_at
            )
            VALUES (
                $1, TRUE, NOW(), NOW(),
                CASE WHEN $2::BIGINT IS NOT NULL AND EXISTS (SELECT 1 FROM api_tools WHERE id = $2) THEN $2 ELSE NULL END,
                $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15
            )
            "#,
        )
        .bind(&item.tenant_id)
        .bind(item.api_tool_id)
        .bind(&item.tool_code)
        .bind(&item.tool_name)
        .bind(&item.session_id)
        .bind(&item.request_payload)
        .bind(&item.response_payload)
        .bind(item.execution_time_ms)
        .bind(item.success)
        .bind(&item.error_message)
        .bind(&item.system_tool_name)
        .bind(&item.toon_response_payload)
        .bind(item.raw_response_size)
        .bind(item.toon_response_size)
        .bind(item.executed_at)
        .execute(&mut *tx)
        .await
        {
            tracing::warn!(error = %e, "Failed inserting tool execution log row");
        }
    }

    if let Err(e) = tx.commit().await {
        tracing::warn!(error = %e, "Failed committing log batch tx");
    }
}
