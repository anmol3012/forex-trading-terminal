use forexpro_protocol::*;
use utoipa::OpenApi;

#[derive(OpenApi)]
#[openapi(
    info(
        title = "ForexPro Terminal Public API",
        version = "1.0.0",
        description = "API-first Forex Trading Platform REST & WebSocket contract (DEMO environment only). Shared by Desktop Trading Terminal, Web Admin Panel, and future Mobile Clients."
    ),
    paths(
        crate::routes::readyz,
        crate::routes::auth_config,
        crate::routes::login,
        crate::routes::register,
        crate::routes::google_login,
        crate::routes::verify_2fa,
        crate::routes::refresh_token,
        crate::routes::logout,
        crate::routes::get_me,
        crate::routes::list_sessions,
        crate::routes::delete_session,
        crate::routes::register_push_token,
        crate::routes::list_instruments,
        crate::routes::list_quotes,
        crate::routes::list_candles,
        crate::routes::preview_order,
        crate::routes::place_order,
        crate::routes::list_orders,
        crate::routes::get_order,
        crate::routes::modify_order,
        crate::routes::cancel_order,
        crate::routes::list_positions,
        crate::routes::modify_position,
        crate::routes::close_position,
        crate::routes::get_account,
        crate::routes::get_history,
        crate::routes::get_statements,
        crate::routes::admin_overview,
        crate::routes::admin_kill_switch,
        crate::routes::admin_update_instrument,
        crate::routes::admin_audit_log,
    ),
    components(schemas(
        HealthStatusDto,
        ApiErrorBody,
        ApiErrorDetail,
        AuthConfigResponse,
        LoginRequest,
        RegisterRequest,
        GoogleLoginRequest,
        LoginResponse,
        Verify2faRequest,
        AuthTokensResponse,
        RefreshTokenRequest,
        LogoutRequest,
        UserProfileDto,
        SessionDto,
        RegisterPushTokenRequest,
        InstrumentDto,
        QuoteDto,
        CandleDto,
        OrderPreviewRequest,
        OrderPreviewResponse,
        PlaceOrderRequest,
        PlaceOrderAcceptedResponse,
        ModifyOrderRequest,
        OrderDto,
        PositionDto,
        ModifyPositionRequest,
        ClosePositionRequest,
        AccountSummaryDto,
        ExecutionDto,
        StatementResponse,
        AdminOverviewDto,
        LpStatusDto,
        SymbolExposureDto,
        KillSwitchRequest,
        UpdateInstrumentAdminRequest,
        AuditLogDto,
        WsClientMessage,
        WsEnvelope
    )),
    tags(
        (name = "System", description = "Service readiness and environment status"),
        (name = "Auth", description = "Authentication, 2FA, token refresh, logout"),
        (name = "Sessions", description = "Profile, device sessions, mobile push registration"),
        (name = "MarketData", description = "Instruments, quotes, OHLCV candles"),
        (name = "Orders", description = "Order margin preview, placement, modification, cancellation"),
        (name = "Positions", description = "Open positions, SL/TP, partial & full close"),
        (name = "Account", description = "Balance, equity, trade history, statements"),
        (name = "Admin", description = "Admin risk limits, kill switch, LP health, audit log")
    )
)]
pub struct ApiDoc;

pub fn openapi_json_pretty() -> Result<String, serde_json::Error> {
    ApiDoc::openapi().to_pretty_json()
}
