//! The pages an agent made for the user, shown in a frame of the desk. They are code of an agent:
//! each is served under a secret name, from the `.lavish` folder of its project only, and with a
//! policy that gives it no network and no way to the app around it.

use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use axum::extract::{Path as Named, Request, State};
use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use pa_orchestra::service::PAGES;

use super::Shared;

pub(super) const ROUTE: &str = "/orchestra-page/{key}/{*file}";
pub(super) const ALONE: &str = "/orchestra-view/{key}/{*file}";
const VIEWS: &str = "/orchestra-view/";
/// `sandbox` holds also where the page is opened without a frame.
const POLICY: &str = "sandbox allow-scripts; default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src data:; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'self'";
const MAX_BYTES: u64 = 8 * 1024 * 1024;

fn kind(file: &Path) -> Option<&'static str> {
    let end = file.extension()?.to_str()?.to_ascii_lowercase();
    Some(match end.as_str() {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        _ => return None,
    })
}

/// The file `wanted` names in `folder`; `None` for anything that is not plainly inside.
fn inside(project: &Path, folder: &Path, wanted: &str) -> Option<PathBuf> {
    if wanted.contains(['\\', ':', '\0']) {
        return None;
    }
    let wanted = Path::new(wanted);
    let plain = |part: Component<'_>| matches!(part, Component::Normal(name) if !name.to_string_lossy().starts_with('.'));
    if !wanted.components().all(plain) {
        return None;
    }
    // The real places: neither the folder nor a file in it may be a link that leads out.
    let real = project.canonicalize().ok()?.join(folder.file_name()?);
    let folder = folder.canonicalize().ok()?;
    let file = folder.join(wanted).canonicalize().ok()?;
    let held = folder == real && file.starts_with(&folder);
    held.then_some(file)
}

fn read(project: &Path, folder: &Path, wanted: &str) -> Option<(&'static str, Vec<u8>)> {
    let file = inside(project, folder, wanted)?;
    // Of the real file: a link may be named otherwise.
    let kind = kind(&file)?;
    if !file.is_file() {
        return None;
    }
    let mut held = Vec::new();
    let mut open = File::open(file).ok()?.take(MAX_BYTES + 1);
    open.read_to_end(&mut held).ok()?;
    (held.len() as u64 <= MAX_BYTES).then_some((kind, held))
}

pub(super) async fn route(
    State(shared): State<Arc<Shared>>,
    Named((key, file)): Named<(String, String)>,
) -> Response {
    let Some((project, folder)) = shared.service.page_folder(&key) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let found = tokio::task::spawn_blocking(move || read(&project, &folder, &file)).await;
    let Ok(Some((kind, held))) = found else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let headers = [
        (header::CONTENT_TYPE, kind),
        (header::CACHE_CONTROL, "no-store"),
    ];
    (headers, held).into_response()
}

/// A page in a tab of its own: in a frame there too, whose surroundings keep it from going elsewhere.
pub(super) async fn alone(request: Request) -> Response {
    let path = request.uri().path();
    let Some(page) = path.strip_prefix(VIEWS) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    // As it came, so still encoded; what could end the attribute never comes from the app.
    if page.contains(['"', '\'', '<', '>', '&']) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let frame = format!(
        "<!doctype html><html lang=\"vi\"><meta charset=\"utf-8\"><title>Trang xem</title>\
         <style>html,body,iframe{{margin:0;border:0;width:100%;height:100%;display:block}}</style>\
         <iframe title=\"Trang xem\" sandbox=\"allow-scripts\" src=\"{PAGES}{page}\"></iframe>"
    );
    Html(frame).into_response()
}

/// The policy of an answer under `path`.
pub(super) fn policy(path: &str, of_app: &'static str) -> &'static str {
    let own = path.starts_with(PAGES);
    if own { POLICY } else { of_app }
}
