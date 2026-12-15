pub mod models;

use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use uuid::Uuid;

use crate::config::AppConfig;
use crate::crypto::bcrypt_hash;

pub const DEFAULT_TENANT_ID: &str = "DEFAULT";
const SCHEMA_SQL: &str = include_str!("../../schema.sql");

pub async fn init_db(config: &AppConfig) -> anyhow::Result<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(config.db_max_connections)
        .min_connections(config.db_min_connections)
        .acquire_timeout(std::time::Duration::from_secs(30))
        .idle_timeout(std::time::Duration::from_secs(300))
        .max_lifetime(std::time::Duration::from_secs(600))
        .connect(&config.database_url)
        .await?;

    sqlx::raw_sql(SCHEMA_SQL).execute(&pool).await?;
    tracing::info!("PostgreSQL schema initialized successfully");

    Ok(pool)
}

pub async fn run_local_dev_bootstrap(pool: &PgPool, config: &AppConfig) -> anyhow::Result<()> {
    if !config.env.is_local_or_dev() || !config.local_bootstrap_enabled {
        return Ok(());
    }

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM admin_credentials")
        .fetch_one(pool)
        .await?;

    if count > 0 {
        return Ok(());
    }

    let tenant_id = Uuid::new_v4().to_string();
    let password_hash = bcrypt_hash(&config.local_bootstrap_password)?;
    let email = config.local_bootstrap_email.trim().to_ascii_lowercase();
    let username = config.local_bootstrap_username.trim();

    sqlx::query(
        r#"
        INSERT INTO admin_credentials (
            tenant_id, username, password_hash, email, email_verified,
            failed_login_attempts, first_login, plan_type, created_at, updated_at
        )
        VALUES ($1, $2, $3, $4, TRUE, 0, TRUE, 'FREE', NOW(), NOW())
        "#,
    )
    .bind(&tenant_id)
    .bind(username)
    .bind(&password_hash)
    .bind(&email)
    .execute(pool)
    .await?;

    tracing::info!(
        username = %username,
        email = %email,
        tenant_id = %tenant_id,
        "LocalDevBootstrap created default admin user"
    );

    Ok(())
}
