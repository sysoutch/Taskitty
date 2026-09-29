//! Stable service entry routes for the independently-built web client.

use axum::response::Redirect;

/// The independently built TypeScript client is the canonical web UI. Keep
/// the public root stable while avoiding a second, divergent HTML application.
pub async fn public_home() -> Redirect {
    Redirect::temporary("/web/")
}

pub async fn backstage() -> Redirect {
    Redirect::temporary("/web/?backstage=1")
}
