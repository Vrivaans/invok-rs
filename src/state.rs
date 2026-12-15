use sqlx::PgPool;
use std::sync::Arc;
use std::time::Instant;

use crate::config::AppConfig;
use crate::crypto::EncryptionService;
use crate::services::access_token::AccessTokenService;
use crate::services::analytics::AnalyticsService;
use crate::services::auth::AdminAuthService;
use crate::services::discovery::ToolDiscoveryService;
use crate::services::dynamic_token::DynamicTokenManager;
use crate::services::email::ResendEmailService;
use crate::services::execution::ToolExecutionService;
use crate::services::export::ExportService;
use crate::services::frontend_key::FrontendApiKeyService;
use crate::services::import::ImportService;
use crate::services::log_batch::LogBatchProcessor;
use crate::services::mcp_bridge_export::McpBridgeExportService;
use crate::services::mcp_rpc::McpRpcHandlerService;
use crate::services::memory::MemoryService;
use crate::services::n8n_export::N8nWorkflowExportService;
use crate::services::openapi::OpenApiService;
use crate::services::provider::ApiProviderService;
use crate::services::quota::QuotaService;
use crate::services::rate_limiter::IpRateLimiterService;
use crate::services::sandbox::SandboxService;
use crate::services::tool::ApiToolService;
use crate::services::tool_cache::ToolCacheManager;
use crate::util::ssrf::{SsrfSafeResolver, SsrfValidator};

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<AppConfig>,
    pub db: PgPool,
    pub encryption: EncryptionService,
    pub ssrf_validator: Arc<SsrfValidator>,
    pub http_client: reqwest::Client,
    pub started_at: Instant,

    pub rate_limiter: IpRateLimiterService,
    pub quota_service: QuotaService,
    pub tool_cache: ToolCacheManager,
    pub access_token_service: AccessTokenService,
    pub frontend_key_service: FrontendApiKeyService,
    pub dynamic_token_manager: DynamicTokenManager,
    pub sandbox_service: SandboxService,
    pub auth_service: AdminAuthService,
    pub provider_service: ApiProviderService,
    pub tool_service: ApiToolService,
    pub execution_service: ToolExecutionService,
    pub openapi_service: OpenApiService,
    pub discovery_service: ToolDiscoveryService,
    pub mcp_rpc_service: McpRpcHandlerService,
    pub analytics_service: AnalyticsService,
    pub import_service: ImportService,
    pub export_service: ExportService,
    pub mcp_bridge_export_service: McpBridgeExportService,
    pub n8n_export_service: N8nWorkflowExportService,
}

pub struct AppRuntime {
    pub state: AppState,
    pub log_batch_shutdown: tokio::sync::oneshot::Sender<()>,
}

impl AppRuntime {
    pub fn build(config: AppConfig, db: PgPool) -> anyhow::Result<Self> {
        let config = Arc::new(config);
        let encryption = EncryptionService::new(&config.encryption_key, config.env.is_prod())?;
        let ssrf_validator = Arc::new(SsrfValidator::new(
            config.ssrf_allow_private_networks,
            &config.ssrf_allowed_hosts,
        ));

        let http_client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(config.http_connect_timeout)
            .timeout(config.http_read_timeout)
            .dns_resolver(Arc::new(SsrfSafeResolver::new(Arc::clone(&ssrf_validator))))
            .build()?;

        let rate_limiter = IpRateLimiterService::new(
            config.sandbox_rate_limit_max_per_ip,
            config.sandbox_rate_limit_window_hours,
            config.register_rate_limit_max_per_ip,
            config.register_rate_limit_window_hours,
        );
        let quota_service = QuotaService::new(db.clone(), Arc::clone(&config));
        let email_service = ResendEmailService::new(Arc::clone(&config), http_client.clone());
        let tool_cache = ToolCacheManager::new(db.clone());
        let access_token_service = AccessTokenService::new(db.clone(), encryption.clone());
        let frontend_key_service = FrontendApiKeyService::new(db.clone());
        let dynamic_token_manager = DynamicTokenManager::new(
            http_client.clone(),
            encryption.clone(),
            Arc::clone(&ssrf_validator),
        );
        let (log_batch, log_batch_shutdown) = LogBatchProcessor::spawn(db.clone());
        let memory_service = MemoryService::new(db.clone());
        let analytics_service = AnalyticsService::new(db.clone());
        let import_service = ImportService::new(
            db.clone(),
            encryption.clone(),
            quota_service.clone(),
            tool_cache.clone(),
        );
        let export_service =
            ExportService::new(db.clone(), encryption.clone(), quota_service.clone());
        let mcp_bridge_export_service = McpBridgeExportService::new(export_service.clone());
        let n8n_export_service = N8nWorkflowExportService::new(export_service.clone());

        let sandbox_service = SandboxService::new(
            db.clone(),
            Arc::clone(&config),
            tool_cache.clone(),
            dynamic_token_manager.clone(),
        );

        let auth_service = AdminAuthService::new(
            db.clone(),
            Arc::clone(&config),
            quota_service.clone(),
            email_service,
            access_token_service.clone(),
            frontend_key_service.clone(),
            sandbox_service.clone(),
            rate_limiter.clone(),
        );

        let provider_service = ApiProviderService::new(
            db.clone(),
            encryption.clone(),
            quota_service.clone(),
            tool_cache.clone(),
        );

        let tool_service = ApiToolService::new(
            db.clone(),
            quota_service.clone(),
            tool_cache.clone(),
            http_client.clone(),
            Arc::clone(&ssrf_validator),
        );

        let execution_service = ToolExecutionService::new(
            db.clone(),
            http_client.clone(),
            encryption.clone(),
            Arc::clone(&ssrf_validator),
            quota_service.clone(),
            tool_cache.clone(),
            dynamic_token_manager.clone(),
            log_batch,
            memory_service,
            import_service.clone(),
        );

        let openapi_service = OpenApiService::new(quota_service.clone(), tool_cache.clone());
        let discovery_service =
            ToolDiscoveryService::new(Arc::clone(&config), db.clone(), tool_cache.clone());
        let mcp_rpc_service = McpRpcHandlerService::new(
            Arc::clone(&config),
            discovery_service.clone(),
            execution_service.clone(),
        );

        let state = AppState {
            config,
            db,
            encryption,
            ssrf_validator,
            http_client,
            started_at: Instant::now(),
            rate_limiter,
            quota_service,
            tool_cache,
            access_token_service,
            frontend_key_service,
            dynamic_token_manager,
            sandbox_service,
            auth_service,
            provider_service,
            tool_service,
            execution_service,
            openapi_service,
            discovery_service,
            mcp_rpc_service,
            analytics_service,
            import_service,
            export_service,
            mcp_bridge_export_service,
            n8n_export_service,
        };

        Ok(Self {
            state,
            log_batch_shutdown,
        })
    }
}
