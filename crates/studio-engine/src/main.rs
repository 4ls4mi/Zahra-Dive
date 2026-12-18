//! ALSAMI AI Code Studio engine (Rust). A drop-in replacement for `app/server.py`: same port,
//! same routes, same files. Run: `studio-engine [--port 8765] [--parent <pid>]`.

mod app;
mod legacy;
mod model;
mod routes;
mod session;
mod side;
mod winproc;

use std::sync::Arc;
use std::sync::atomic::Ordering;

/// Exit, closing every chat and the model, once every app that uses this engine is gone: the one
/// that started it and each that adopted it (`/api/adopt`) — the Studio and Zahra can share it.
pub(crate) fn watch_parent(app: Arc<app::App>) {
    let handle = tokio::runtime::Handle::current();
    std::thread::spawn(move || {
        let any_alive = |app: &app::App| app.users.lock().iter().any(|&p| winproc::alive(p));
        loop {
            if app.users.lock().is_empty() {
                return;
            }
            if any_alive(&app) {
                std::thread::sleep(std::time::Duration::from_millis(1000));
                continue;
            }
            // a moment for a newly opened app to adopt us
            std::thread::sleep(std::time::Duration::from_millis(1500));
            if !any_alive(&app) {
                break;
            }
        }
        handle.block_on(shutdown(app));
        std::process::exit(0);
    });
}

async fn shutdown(app: Arc<app::App>) {
    app.model.shutting_down.store(true, Ordering::SeqCst);
    app.model.focus.store(false, Ordering::SeqCst);
    for s in app.all() {
        s.stop().await;
    }
    let port = app.model.port();
    model::stop(&app, port).await;
    app.legacy.stop().await;
}

fn arg(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_env_filter(
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "studio_engine=info".into()),
    ).init();
    let paths = studio_core::Paths::discover().ok_or_else(|| anyhow::anyhow!("Studio folder not found (no models.json). Set CODE_STUDIO_ROOT."))?;
    paths.ensure_dirs();
    let port: u16 = arg("--port")
        .or_else(|| std::env::var("CODE_STUDIO_PORT").ok())
        .and_then(|p| p.parse().ok())
        .unwrap_or(8765);
    let app = app::App::new(paths, port);
    if let Some(pid) = arg("--parent").and_then(|p| p.parse::<u32>().ok()) {
        app.parent.store(pid, Ordering::SeqCst);
        app.add_user(pid);
        watch_parent(app.clone());
    }
    tokio::spawn(model::tail_log(app.clone()));
    let _ = app.auth_status();
    let router = axum::Router::new().fallback(routes::handle).with_state(app.clone());
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    println!("Code Studio engine (Rust) on http://127.0.0.1:{port}/");
    let a = app.clone();
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            let _ = tokio::signal::ctrl_c().await;
            shutdown(a).await;
        })
        .await?;
    Ok(())
}
