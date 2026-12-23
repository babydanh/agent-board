//! The Board's routes under the app's own address. The page knows only the app's token; the Board's
//! never reaches it. Bytes of a socket pass untouched in both directions.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::http::header::{self, HeaderValue};
use axum::http::uri::{PathAndQuery, Uri};
use axum::response::{IntoResponse, Response};
use axum::{Router, routing};
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use tokio::net::TcpStream;
use url::form_urlencoded;

use super::board::{Board, Target};
use super::{Shared, asked, text};
use crate::auth;

/// The routes the page uses. Hooks and the agents' own routes stay at the Board's address, whose
/// token they carry.
pub(super) fn routes() -> Router<Arc<Shared>> {
    Router::new()
        .route("/ws", routing::get(socket))
        .route("/terminal/{id}", routing::get(socket))
        .route("/api/voice/{route}", routing::post(bearer))
        .route("/api/library/proofs/{id}", routing::get(bearer))
        // A share link carries its own secret, which the Board checks.
        .route("/share/{token}", routing::get(shared_link))
        .route("/share-ws/{token}", routing::get(shared_link))
}

async fn socket(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    let url = request.uri().path_and_query().map(PathAndQuery::as_str);
    if !auth::standalone_token_valid(url, &shared.token) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    relay(&shared, request, Access::Token).await
}

async fn bearer(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    let given = text(request.headers(), &header::AUTHORIZATION);
    if !auth::bearer_token_valid(given, &shared.token) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    relay(&shared, request, Access::Bearer).await
}

async fn shared_link(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    relay(&shared, request, Access::None).await
}

/// How the Board is shown that the app may ask.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Access {
    None,
    Token,
    Bearer,
}

async fn relay(shared: &Arc<Shared>, request: Request, access: Access) -> Response {
    let host = text(request.headers(), &header::HOST);
    // The Board would check it, but it only sees the origin given to it here.
    if !auth::is_allowed_ws_origin(text(request.headers(), &header::ORIGIN), host) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(board) = &shared.board else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match pass(shared, board, request, access).await {
        Ok(response) => response,
        Err(message) => (StatusCode::BAD_GATEWAY, message).into_response(),
    }
}

/// A Board that was started again has another port: one more look before giving up.
async fn connect(board: &Board, access: Access) -> Result<(Target, TcpStream), String> {
    for _ in 0..2 {
        // Whoever has no token starts nothing, and a Board just started has no links to show.
        let target = if access == Access::None {
            board.running().await.ok_or("Không mở được liên kết.")?
        } else {
            board.target().await?
        };
        if let Ok(stream) = TcpStream::connect(&target.authority).await {
            return Ok((target, stream));
        }
        board.forget(&target).await;
    }
    Err("Board không trả lời.".to_owned())
}

async fn pass(
    shared: &Arc<Shared>,
    board: &Board,
    mut request: Request,
    access: Access,
) -> Result<Response, String> {
    let (target, stream) = connect(board, access).await?;
    let gone = |_| "Mất kết nối với Board.".to_owned();
    let stream = TokioIo::new(stream);
    let (mut sender, connection) = http1::handshake::<_, Body>(stream).await.map_err(gone)?;
    tokio::spawn(connection.with_upgrades());

    let page = hyper::upgrade::on(&mut request);
    address(&mut request, &target, access).ok_or("Địa chỉ không hợp lệ.")?;
    let mut answer = sender.send_request(request).await.map_err(gone)?;
    if answer.status() == StatusCode::SWITCHING_PROTOCOLS {
        let served = hyper::upgrade::on(&mut answer);
        let stop = shared.stop.clone();
        tokio::spawn(async move {
            let (Ok(page), Ok(served)) = tokio::join!(page, served) else {
                return;
            };
            let (mut page, mut served) = (TokioIo::new(page), TokioIo::new(served));
            tokio::select! {
                _ = tokio::io::copy_bidirectional(&mut page, &mut served) => {}
                () = asked(stop) => {}
            }
        });
    }
    Ok(answer.map(Body::new))
}

/// Makes the request one of the Board's own page: its address, its origin, its token.
fn address(request: &mut Request, target: &Target, access: Access) -> Option<()> {
    let token = &target.config.token;
    let path = request.uri().path().to_owned();
    let path = if access == Access::Token {
        let kept = form_urlencoded::parse(request.uri().query().unwrap_or("").as_bytes());
        let query = form_urlencoded::Serializer::new(String::new())
            .extend_pairs(kept.filter(|(name, _)| name != "token"))
            .append_pair("token", token)
            .finish();
        format!("{path}?{query}")
    } else {
        path
    };
    *request.uri_mut() = path.parse::<Uri>().ok()?;
    let headers = request.headers_mut();
    headers.insert(header::HOST, target.authority.parse().ok()?);
    if headers.contains_key(header::ORIGIN) {
        let origin = format!("http://{}", target.authority);
        headers.insert(header::ORIGIN, origin.parse().ok()?);
    }
    headers.remove(header::AUTHORIZATION);
    if access == Access::Bearer {
        let mut bearer = HeaderValue::try_from(format!("Bearer {token}")).ok()?;
        bearer.set_sensitive(true);
        headers.insert(header::AUTHORIZATION, bearer);
    }
    Some(())
}
