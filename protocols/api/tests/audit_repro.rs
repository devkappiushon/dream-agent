use axum::body::Body;
use axum::http::{Request, StatusCode};
use tower::ServiceExt;
fn tmp() -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!(
        "dream-api-audit-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}
#[tokio::test]
async fn empty_token_never_authenticates() {
    let d = tmp();
    let app =
        dream_api::ApiServer::new_with_token("127.0.0.1:0", "supervised", Some(String::new()))
            .with_data_dir(d.clone())
            .with_workspace(d)
            .router();
    let res = app
        .oneshot(
            Request::builder()
                .uri("/v1/status")
                .header("authorization", "Bearer ")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}
#[tokio::test]
async fn no_permissive_cors_for_evil_origin() {
    let d = tmp();
    let app = dream_api::ApiServer::new_with_token("127.0.0.1:0", "supervised", None)
        .with_data_dir(d.clone())
        .with_workspace(d)
        .router();
    let res = app
        .oneshot(
            Request::builder()
                .method("OPTIONS")
                .uri("/v1/status")
                .header("origin", "https://evil.example")
                .header("access-control-request-method", "GET")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let acao = res
        .headers()
        .get("access-control-allow-origin")
        .map(|v| v.to_str().unwrap().to_string());
    assert!(
        acao.as_deref() != Some("*") && acao.as_deref() != Some("https://evil.example"),
        "acao={acao:?}"
    );
}
#[tokio::test]
async fn observe_mode_blocks_mutating_endpoints() {
    let d = tmp();
    let app = dream_api::ApiServer::new_with_token("127.0.0.1:0", "observe", None)
        .with_data_dir(d.clone())
        .with_workspace(d)
        .router();
    let body = serde_json::json!({"workflow":{"name":"x","description":"","steps":[]}}).to_string();
    let res = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/workflows/save")
                .header("content-type", "application/json")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}
