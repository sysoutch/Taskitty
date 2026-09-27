use std::{env, net::SocketAddr, sync::Arc};

use argon2::{
    Argon2,
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString, rand_core::OsRng},
};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    response::{Html, IntoResponse},
    routing::{get, post},
};
use chrono::{Duration, Utc};
use jsonwebtoken::{DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use tower_http::{cors::CorsLayer, trace::TraceLayer};
use tracing::info;
use uuid::Uuid;

#[derive(Clone)]
struct AppState {
    db: PgPool,
    jwt_secret: Arc<String>,
}
#[derive(Deserialize)]
struct Register {
    email: String,
    password: String,
}
#[derive(Deserialize)]
struct Login {
    email: String,
    password: String,
}
#[derive(Deserialize)]
struct NewDocument {
    collection: String,
    data: Value,
}
#[derive(Deserialize)]
struct ReplaceDocument {
    data: Value,
}
#[derive(Serialize)]
struct TokenResponse {
    token: String,
}
#[derive(Serialize, sqlx::FromRow)]
struct Document {
    id: Uuid,
    collection: String,
    data: Value,
    created_at: chrono::DateTime<Utc>,
    updated_at: chrono::DateTime<Utc>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Claims {
    sub: Uuid,
    role: String,
    exp: usize,
}

type ApiResult<T> = Result<T, ApiError>;
struct ApiError(StatusCode, String);
impl IntoResponse for ApiError {
    fn into_response(self) -> axum::response::Response {
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
}

fn bad(message: impl Into<String>) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, message.into())
}
fn token_for(id: Uuid, role: String, secret: &str) -> ApiResult<String> {
    let exp = (Utc::now() + Duration::hours(12)).timestamp() as usize;
    encode(
        &Header::default(),
        &Claims { sub: id, role, exp },
        &EncodingKey::from_secret(secret.as_bytes()),
    )
    .map_err(|_| {
        ApiError(
            StatusCode::INTERNAL_SERVER_ERROR,
            "could not create token".into(),
        )
    })
}
fn authenticated(headers: &HeaderMap, secret: &str) -> ApiResult<Claims> {
    let raw = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or(ApiError(
            StatusCode::UNAUTHORIZED,
            "missing bearer token".into(),
        ))?;
    decode::<Claims>(
        raw,
        &DecodingKey::from_secret(secret.as_bytes()),
        &Validation::default(),
    )
    .map(|d| d.claims)
    .map_err(|_| {
        ApiError(
            StatusCode::UNAUTHORIZED,
            "invalid or expired bearer token".into(),
        )
    })
}
fn validate_credentials(email: &str, password: &str) -> ApiResult<()> {
    if !email.contains('@') || email.len() > 320 {
        return Err(bad("a valid email is required"));
    }
    if password.len() < 12 {
        return Err(bad("password must be at least 12 characters"));
    }
    Ok(())
}

async fn health() -> Json<Value> {
    Json(json!({"status":"ok"}))
}
async fn landing() -> Html<&'static str> {
    Html(
        "<!doctype html><html><head><title>Global Data Service</title></head><body><main><h1>Global Data Service</h1><p>Secure multi-user JSON API. See <code>/health</code>.</p></main></body></html>",
    )
}
async fn register(
    State(state): State<AppState>,
    Json(input): Json<Register>,
) -> ApiResult<(StatusCode, Json<TokenResponse>)> {
    validate_credentials(&input.email, &input.password)?;
    let salt = SaltString::generate(&mut OsRng);
    let hash = Argon2::default()
        .hash_password(input.password.as_bytes(), &salt)
        .map_err(|_| {
            ApiError(
                StatusCode::INTERNAL_SERVER_ERROR,
                "could not hash password".into(),
            )
        })?
        .serialize()
        .to_string();
    let id = Uuid::new_v4();
    let result =
        sqlx::query("INSERT INTO app_user (id,email,password_hash) VALUES ($1,lower($2),$3)")
            .bind(id)
            .bind(input.email.trim())
            .bind(hash)
            .execute(&state.db)
            .await;
    match result {
        Ok(_) => Ok((
            StatusCode::CREATED,
            Json(TokenResponse {
                token: token_for(id, "member".into(), &state.jwt_secret)?,
            }),
        )),
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => Err(ApiError(
            StatusCode::CONFLICT,
            "email already registered".into(),
        )),
        Err(_) => Err(ApiError(
            StatusCode::INTERNAL_SERVER_ERROR,
            "could not create user".into(),
        )),
    }
}
async fn login(
    State(state): State<AppState>,
    Json(input): Json<Login>,
) -> ApiResult<Json<TokenResponse>> {
    let row: Option<(Uuid, String, String)> =
        sqlx::query_as("SELECT id,password_hash,role FROM app_user WHERE email=lower($1)")
            .bind(input.email.trim())
            .fetch_optional(&state.db)
            .await
            .map_err(|_| {
                ApiError(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "could not load user".into(),
                )
            })?;
    let Some((id, hash, role)) = row else {
        return Err(ApiError(
            StatusCode::UNAUTHORIZED,
            "invalid email or password".into(),
        ));
    };
    let parsed = PasswordHash::new(&hash).map_err(|_| {
        ApiError(
            StatusCode::INTERNAL_SERVER_ERROR,
            "stored password hash is invalid".into(),
        )
    })?;
    Argon2::default()
        .verify_password(input.password.as_bytes(), &parsed)
        .map_err(|_| ApiError(StatusCode::UNAUTHORIZED, "invalid email or password".into()))?;
    Ok(Json(TokenResponse {
        token: token_for(id, role, &state.jwt_secret)?,
    }))
}
async fn create_document(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(input): Json<NewDocument>,
) -> ApiResult<(StatusCode, Json<Document>)> {
    let user = authenticated(&headers, &state.jwt_secret)?;
    if input.collection.trim().is_empty() || input.collection.len() > 100 {
        return Err(bad("collection must be 1 to 100 characters"));
    }
    let document = sqlx::query_as::<_, Document>("INSERT INTO document (id,owner_id,collection,data) VALUES ($1,$2,$3,$4) RETURNING id,collection,data,created_at,updated_at").bind(Uuid::new_v4()).bind(user.sub).bind(input.collection.trim()).bind(input.data).fetch_one(&state.db).await.map_err(|_| ApiError(StatusCode::INTERNAL_SERVER_ERROR, "could not create document".into()))?;
    Ok((StatusCode::CREATED, Json(document)))
}
async fn list_documents(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<Document>>> {
    let user = authenticated(&headers, &state.jwt_secret)?;
    let documents = sqlx::query_as("SELECT id,collection,data,created_at,updated_at FROM document WHERE owner_id=$1 ORDER BY updated_at DESC LIMIT 100").bind(user.sub).fetch_all(&state.db).await.map_err(|_| ApiError(StatusCode::INTERNAL_SERVER_ERROR, "could not list documents".into()))?;
    Ok(Json(documents))
}
async fn replace_document(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(input): Json<ReplaceDocument>,
) -> ApiResult<Json<Document>> {
    let user = authenticated(&headers, &state.jwt_secret)?;
    let document = sqlx::query_as("UPDATE document SET data=$1,updated_at=now() WHERE id=$2 AND owner_id=$3 RETURNING id,collection,data,created_at,updated_at").bind(input.data).bind(id).bind(user.sub).fetch_optional(&state.db).await.map_err(|_| ApiError(StatusCode::INTERNAL_SERVER_ERROR, "could not update document".into()))?.ok_or(ApiError(StatusCode::NOT_FOUND, "document not found".into()))?;
    Ok(Json(document))
}
async fn delete_document(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<StatusCode> {
    let user = authenticated(&headers, &state.jwt_secret)?;
    let result = sqlx::query("DELETE FROM document WHERE id=$1 AND owner_id=$2")
        .bind(id)
        .bind(user.sub)
        .execute(&state.db)
        .await
        .map_err(|_| {
            ApiError(
                StatusCode::INTERNAL_SERVER_ERROR,
                "could not delete document".into(),
            )
        })?;
    if result.rows_affected() == 0 {
        Err(ApiError(StatusCode::NOT_FOUND, "document not found".into()))
    } else {
        Ok(StatusCode::NO_CONTENT)
    }
}

#[tokio::main]
async fn main() {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let database_url = env::var("DATABASE_URL").expect("DATABASE_URL is required");
    let jwt_secret = env::var("JWT_SECRET")
        .ok()
        .filter(|s| s.len() >= 32)
        .expect("JWT_SECRET must be at least 32 bytes");
    let db = PgPoolOptions::new()
        .max_connections(10)
        .connect(&database_url)
        .await
        .expect("could not connect to PostgreSQL");
    sqlx::migrate!("./migrations")
        .run(&db)
        .await
        .expect("database migration failed");
    let origins: Vec<HeaderValue> = env::var("ALLOWED_ORIGINS")
        .unwrap_or_default()
        .split(',')
        .filter_map(|s| s.trim().parse().ok())
        .collect();
    let cors = CorsLayer::new()
        .allow_methods([Method::GET, Method::POST, Method::PUT, Method::DELETE])
        .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE])
        .allow_origin(origins);
    let state = AppState {
        db,
        jwt_secret: Arc::new(jwt_secret),
    };
    let app = Router::new()
        .route("/", get(landing))
        .route("/health", get(health))
        .route("/v1/auth/register", post(register))
        .route("/v1/auth/login", post(login))
        .route("/v1/documents", post(create_document).get(list_documents))
        .route(
            "/v1/documents/{id}",
            axum::routing::put(replace_document).delete(delete_document),
        )
        .layer(cors)
        .layer(TraceLayer::new_for_http())
        .with_state(state);
    let address = SocketAddr::from(([0, 0, 0, 0], 8080));
    info!(%address, "Global Data Service listening");
    axum::serve(
        tokio::net::TcpListener::bind(address)
            .await
            .expect("could not bind socket"),
        app,
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await
    .expect("server failed");
}
