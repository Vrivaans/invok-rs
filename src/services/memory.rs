use sqlx::PgPool;
use uuid::Uuid;

use crate::db::models::{IntentMemory, KnowledgeCategory, KnowledgeMemory};
use crate::error::AppError;

#[derive(Clone)]
pub struct MemoryService {
    db: PgPool,
}

impl MemoryService {
    pub fn new(db: PgPool) -> Self {
        Self { db }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn save_intent(
        &self,
        tenant_id: &str,
        agent_id: &str,
        intent: &str,
        confidence: f64,
        session_id: Option<&str>,
        verified: Option<&str>,
        boundary_hit: Option<&str>,
        tags: Option<&str>,
    ) -> Result<IntentMemory, AppError> {
        let code = Uuid::new_v4().to_string();
        sqlx::query_as::<_, IntentMemory>(
            r#"
            INSERT INTO intent_memories (
                tenant_id, code, enabled, created_at, updated_at,
                agent_id, session_id, intent, verified, confidence,
                boundary_hit, tags, completed
            )
            VALUES ($1, $2, TRUE, NOW(), NOW(), $3, $4, $5, $6, $7, $8, $9, FALSE)
            RETURNING *
            "#,
        )
        .bind(tenant_id)
        .bind(&code)
        .bind(agent_id)
        .bind(session_id)
        .bind(intent)
        .bind(verified)
        .bind(confidence)
        .bind(boundary_hit)
        .bind(tags)
        .fetch_one(&self.db)
        .await
        .map_err(AppError::from_sqlx)
    }

    pub async fn get_intents(
        &self,
        tenant_id: &str,
        agent_id: Option<&str>,
        tags: Option<&str>,
    ) -> Result<Vec<IntentMemory>, AppError> {
        let mut rows = if let Some(aid) = agent_id.map(str::trim).filter(|s| !s.is_empty()) {
            sqlx::query_as::<_, IntentMemory>(
                "SELECT * FROM intent_memories WHERE tenant_id = $1 AND completed = FALSE AND agent_id = $2 ORDER BY created_at DESC",
            )
            .bind(tenant_id)
            .bind(aid)
            .fetch_all(&self.db)
            .await
            .map_err(AppError::from_sqlx)?
        } else {
            sqlx::query_as::<_, IntentMemory>(
                "SELECT * FROM intent_memories WHERE tenant_id = $1 AND completed = FALSE ORDER BY created_at DESC",
            )
            .bind(tenant_id)
            .fetch_all(&self.db)
            .await
            .map_err(AppError::from_sqlx)?
        };

        if let Some(tag_filter) = tags.map(str::trim).filter(|s| !s.is_empty()) {
            let needle = tag_filter.to_ascii_lowercase();
            rows.retain(|r| {
                r.tags
                    .as_deref()
                    .map(|t| t.to_ascii_lowercase().contains(&needle))
                    .unwrap_or(false)
            });
        }
        Ok(rows)
    }

    pub async fn complete_intent(
        &self,
        tenant_id: &str,
        id: i64,
    ) -> Result<IntentMemory, AppError> {
        sqlx::query_as::<_, IntentMemory>(
            "UPDATE intent_memories SET completed = TRUE, updated_at = NOW() WHERE id = $1 AND tenant_id = $2 RETURNING *",
        )
        .bind(id)
        .bind(tenant_id)
        .fetch_optional(&self.db)
        .await
        .map_err(AppError::from_sqlx)?
        .ok_or_else(|| AppError::NotFound(format!("Intent memory not found with id: {id}")))
    }

    pub async fn delete_intent(&self, tenant_id: &str, id: i64) -> Result<(), AppError> {
        let res = sqlx::query("DELETE FROM intent_memories WHERE id = $1 AND tenant_id = $2")
            .bind(id)
            .bind(tenant_id)
            .execute(&self.db)
            .await
            .map_err(AppError::from_sqlx)?;
        if res.rows_affected() == 0 {
            return Err(AppError::NotFound(format!(
                "Intent memory not found with id: {id}"
            )));
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn save_knowledge(
        &self,
        tenant_id: &str,
        title: &str,
        category_raw: &str,
        content_what: &str,
        content_why: Option<&str>,
        content_where: Option<&str>,
        content_learned: Option<&str>,
    ) -> Result<KnowledgeMemory, AppError> {
        let cat = KnowledgeCategory::from_str_strict(category_raw).ok_or_else(|| {
            AppError::BadRequest(format!(
                "Invalid knowledge category '{category_raw}'. Use ARCHITECTURE, BUGFIX, DECISION, PATTERN, LEARNING, DISCOVERY, CONFIG, or MANUAL."
            ))
        })?;
        let code = Uuid::new_v4().to_string();

        sqlx::query_as::<_, KnowledgeMemory>(
            r#"
            INSERT INTO knowledge_memories (
                tenant_id, code, enabled, created_at, updated_at,
                title, category, content_what, content_why, content_where, content_learned
            )
            VALUES ($1, $2, TRUE, NOW(), NOW(), $3, $4, $5, $6, $7, $8)
            RETURNING *
            "#,
        )
        .bind(tenant_id)
        .bind(&code)
        .bind(title)
        .bind(cat.as_str())
        .bind(content_what)
        .bind(content_why)
        .bind(content_where)
        .bind(content_learned)
        .fetch_one(&self.db)
        .await
        .map_err(AppError::from_sqlx)
    }

    pub async fn search_knowledge(
        &self,
        tenant_id: &str,
        query: Option<&str>,
        category: Option<&str>,
    ) -> Result<Vec<KnowledgeMemory>, AppError> {
        let mut rows = if let Some(cat_raw) = category.map(str::trim).filter(|s| !s.is_empty()) {
            let cat = KnowledgeCategory::from_str_strict(cat_raw).ok_or_else(|| {
                AppError::BadRequest(format!("Invalid knowledge category: {cat_raw}"))
            })?;
            sqlx::query_as::<_, KnowledgeMemory>(
                "SELECT * FROM knowledge_memories WHERE tenant_id = $1 AND category = $2 ORDER BY created_at DESC",
            )
            .bind(tenant_id)
            .bind(cat.as_str())
            .fetch_all(&self.db)
            .await
            .map_err(AppError::from_sqlx)?
        } else {
            sqlx::query_as::<_, KnowledgeMemory>(
                "SELECT * FROM knowledge_memories WHERE tenant_id = $1 ORDER BY created_at DESC",
            )
            .bind(tenant_id)
            .fetch_all(&self.db)
            .await
            .map_err(AppError::from_sqlx)?
        };

        if let Some(q) = query.map(str::trim).filter(|s| !s.is_empty()) {
            let needle = q.to_ascii_lowercase();
            rows.retain(|k| {
                k.title.to_ascii_lowercase().contains(&needle)
                    || k.content_what
                        .as_deref()
                        .map(|s| s.to_ascii_lowercase().contains(&needle))
                        .unwrap_or(false)
                    || k.content_why
                        .as_deref()
                        .map(|s| s.to_ascii_lowercase().contains(&needle))
                        .unwrap_or(false)
                    || k.content_where
                        .as_deref()
                        .map(|s| s.to_ascii_lowercase().contains(&needle))
                        .unwrap_or(false)
                    || k.content_learned
                        .as_deref()
                        .map(|s| s.to_ascii_lowercase().contains(&needle))
                        .unwrap_or(false)
            });
        }
        Ok(rows)
    }

    pub async fn delete_knowledge(&self, tenant_id: &str, id: i64) -> Result<(), AppError> {
        let res = sqlx::query("DELETE FROM knowledge_memories WHERE id = $1 AND tenant_id = $2")
            .bind(id)
            .bind(tenant_id)
            .execute(&self.db)
            .await
            .map_err(AppError::from_sqlx)?;
        if res.rows_affected() == 0 {
            return Err(AppError::NotFound(format!(
                "Knowledge memory not found with id: {id}"
            )));
        }
        Ok(())
    }
}
