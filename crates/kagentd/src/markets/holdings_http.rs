//! The routes of the owner's holdings (markets.md section 14.4). Every handler is one call into `Markets`. These routes are in the owner's table of
//! `server.rs`, so an agent token is refused; the `market` tool reads holdings and never writes.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;
use serde_json::Value;

use super::holdings::LotInput;
use crate::server::{bad_request, not_found, ApiResult, HttpError};
use crate::AppState;

fn status(why: String) -> HttpError {
    if why.starts_with("no lot ") || why.starts_with("you hold no ") { not_found(why) } else { bad_request(why) }
}

fn input(body: Value) -> Result<LotInput, String> {
    serde_json::from_value(body).map_err(|_| "a lot is {ticker, quantity, price, date?, note?}, the amounts as text".to_string())
}

pub async fn get(State(st): State<Arc<AppState>>) -> Json<Value> {
    Json(st.markets.holdings_json())
}

pub async fn post(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<(StatusCode, Json<Value>)> {
    let i = input(body).map_err(bad_request)?;
    st.markets.add_lot(i).map(|v| (StatusCode::CREATED, Json(v))).map_err(status)
}

pub async fn put_lot(State(st): State<Arc<AppState>>, Path(id): Path<i64>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    let i = input(body).map_err(bad_request)?;
    st.markets.update_lot(id, i).map(Json).map_err(status)
}

pub async fn delete_lot(State(st): State<Arc<AppState>>, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    st.markets.delete_lot(id).map(|()| StatusCode::NO_CONTENT).map_err(status)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stop {
    #[serde(default)]
    pub stop: Value,
}

pub async fn put_stop(State(st): State<Arc<AppState>>, Path(ticker): Path<String>, Json(body): Json<Stop>) -> ApiResult<Json<Value>> {
    st.markets.set_stop(&ticker, &body.stop).map(Json).map_err(status)
}

pub async fn delete_position(State(st): State<Arc<AppState>>, Path(ticker): Path<String>) -> ApiResult<StatusCode> {
    st.markets.delete_position(&ticker).map(|()| StatusCode::NO_CONTENT).map_err(status)
}
