//! The routes of the datasets of the Hub (datasets.md sections 10 and 11, api.md section 19b). The owner's: the API token only (an agent
//! token, a run token and a capture key are refused by the route table). Bodies are parsed into types with `deny_unknown_fields`. The
//! handler of the download is the only maker of `DatasetClick`: no tool, agent route or MCP tool reaches a download. Each handler is a thin
//! door to a function of the datasets part, so the tests answer the table with fakes.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use super::download::DownloadReq;
use super::{Error, HubDatasets, GB, MAX_FILE, MAX_TOTAL, WARN_TOTAL};
use crate::local_models::download_url::DatasetClick;
use crate::server::{bad_request, not_found, HttpError};
use crate::training::dataset_rows::MAX_FILES;
use crate::AppState;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PreviewReq {
    repo: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RowsReq {
    preview_id: String,
    config: String,
    split: String,
}

/// A refusal as its status: 400, 404, 409, 429 (with `waitS` and `bucket` beside the error) or 502.
pub fn answer(e: Error) -> Response {
    match e {
        Error::Bad(m) => bad_request(m).into_response(),
        Error::Missing(m) => not_found(m).into_response(),
        Error::Conflict(m) => HttpError(StatusCode::CONFLICT, "conflict", m).into_response(),
        Error::Upstream(m) => HttpError(StatusCode::BAD_GATEWAY, "upstream", m).into_response(),
        Error::Limited { text, wait_s, bucket } => (StatusCode::TOO_MANY_REQUESTS, Json(json!({"error": {"code": "rate_limited", "message": text}, "waitS": wait_s, "bucket": bucket}))).into_response(),
    }
}

fn parse<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, HttpError> {
    serde_json::from_slice(body).map_err(|e| bad_request(format!("not a request of this route: {}", super::cells::clean_cut(&e.to_string(), 300))))
}

fn done(r: Result<Response, Response>) -> Response {
    r.unwrap_or_else(|e| e)
}

pub async fn preview_with(ds: &Arc<HubDatasets>, body: &[u8]) -> Response {
    done(async {
        let req: PreviewReq = parse(body).map_err(IntoResponse::into_response)?;
        let p = ds.preview(&req.repo).await.map_err(answer)?;
        Ok((StatusCode::OK, Json(json!(&*p))).into_response())
    }
    .await)
}

pub async fn rows_with(ds: &Arc<HubDatasets>, body: &[u8]) -> Response {
    done(async {
        let req: RowsReq = parse(body).map_err(IntoResponse::into_response)?;
        let v = match ds.preview_rows(&req.preview_id, &req.config, &req.split).await.map_err(answer)? {
            Ok(rows) => json!(rows),
            Err(viewer) => json!({"viewer": viewer}),
        };
        Ok((StatusCode::OK, Json(v)).into_response())
    }
    .await)
}

pub fn list_with(ds: &Arc<HubDatasets>) -> Response {
    let rows = ds.lm.download_rows();
    let items: Vec<Value> = ds.items().iter().map(|i| HubDatasets::item_view(i, &rows)).collect();
    (StatusCode::OK, Json(json!({"items": items, "limits": {"maxFiles": MAX_FILES, "maxTotalGb": MAX_TOTAL / GB, "warnGb": WARN_TOTAL / GB, "maxFileGb": MAX_FILE / GB}}))).into_response()
}

pub async fn download_with(ds: &Arc<HubDatasets>, body: &[u8]) -> Response {
    done(async {
        let req: DownloadReq = parse(body).map_err(IntoResponse::into_response)?;
        let item = ds.start_files(DatasetClick(()), req).await.map_err(answer)?;
        Ok((StatusCode::ACCEPTED, Json(json!({"item": HubDatasets::item_view(&item, &ds.lm.download_rows())}))).into_response())
    }
    .await)
}

pub fn cancel_with(ds: &Arc<HubDatasets>, key: &str) -> Response {
    match ds.cancel(key) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => answer(e),
    }
}

pub async fn prepare_with(ds: &Arc<HubDatasets>, key: &str) -> Response {
    match ds.prepare(key).await {
        Ok(()) => (StatusCode::ACCEPTED, Json(json!({"key": key}))).into_response(),
        Err(e) => answer(e),
    }
}

pub fn remove_with(ds: &Arc<HubDatasets>, key: &str) -> Response {
    match ds.remove(key) {
        Ok(left) => (StatusCode::OK, Json(json!({"leftInPlace": left}))).into_response(),
        Err(e) => answer(e),
    }
}

/// `POST /api/training/hub/preview {repo}`: 200 `Preview`.
pub async fn preview(State(st): State<Arc<AppState>>, body: Bytes) -> Response {
    preview_with(&st.hub_datasets, &body).await
}

/// `POST /api/training/hub/preview/rows {previewId, config, split}`: `RowsView`, or `{viewer}` when the viewer gave no rows.
pub async fn preview_rows(State(st): State<Arc<AppState>>, body: Bytes) -> Response {
    rows_with(&st.hub_datasets, &body).await
}

/// `GET /api/training/hub/datasets`: the items with each file's bytes and state from its download row, and the limits.
pub async fn list(State(st): State<Arc<AppState>>) -> Response {
    list_with(&st.hub_datasets)
}

/// `POST /api/training/hub/datasets DownloadReq`: 202 `{item}`.
pub async fn download(State(st): State<Arc<AppState>>, body: Bytes) -> Response {
    download_with(&st.hub_datasets, &body).await
}

/// `POST /api/training/hub/datasets/{key}/cancel`: 204.
pub async fn cancel(State(st): State<Arc<AppState>>, Path(key): Path<String>) -> Response {
    cancel_with(&st.hub_datasets, &key)
}

/// `POST /api/training/hub/datasets/{key}/prepare`: 202; only from `needsPrepare`, or `failed` with every file done.
pub async fn prepare(State(st): State<Arc<AppState>>, Path(key): Path<String>) -> Response {
    prepare_with(&st.hub_datasets, &key).await
}

/// `DELETE /api/training/hub/datasets/{key}`: 200 `{leftInPlace}`.
pub async fn remove(State(st): State<Arc<AppState>>, Path(key): Path<String>) -> Response {
    remove_with(&st.hub_datasets, &key)
}
