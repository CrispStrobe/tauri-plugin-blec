use futures::StreamExt;
use once_cell::sync::OnceCell;
use tauri::{
    async_runtime,
    plugin::{Builder, TauriPlugin},
    Wry,
};

#[cfg(target_os = "android")]
mod android;
mod commands;
mod error;
mod handler;
pub mod models;

pub use error::Error;
pub use handler::Handler;
pub use handler::{OnDisconnectHandler, SubscriptionHandler};

static HANDLER: OnceCell<Handler> = OnceCell::new();

/// Initializes the plugin.
/// # Panics
/// Panics if the handler cannot be initialized.
pub fn init() -> TauriPlugin<Wry> {
    let handler = async_runtime::block_on(Handler::new()).expect("failed to initialize handler");
    let _ = HANDLER.set(handler);

    #[allow(unused)]
    Builder::new("blec")
        .invoke_handler(commands::commands())
        .setup(|app, api| {
            #[cfg(target_os = "android")]
            android::init(app, api)?;
            async_runtime::spawn(handle_events());
            Ok(())
        })
        .build()
}

/// Registers the plugin immediately and initializes the platform BLE handler in the background.
///
/// This is intended for applications where Bluetooth is optional. On Linux, creating btleplug's
/// manager can wait for D-Bus service activation (25 seconds with a missing BlueZ service).
/// [`init`] necessarily blocks the application's first window for that whole interval and then
/// panics. This variant keeps the command surface registered while initialization is pending;
/// Rust and JavaScript calls receive `HandlerNotInitialized` until the handler is ready, and keep
/// receiving that ordinary error if the host has no usable Bluetooth service.
pub fn init_nonblocking() -> TauriPlugin<Wry> {
    #[allow(unused)]
    Builder::new("blec")
        .invoke_handler(commands::commands())
        .setup(|app, api| {
            #[cfg(target_os = "android")]
            android::init(app, api)?;
            async_runtime::spawn(async {
                match Handler::new().await {
                    Ok(handler) => {
                        if HANDLER.set(handler).is_ok() {
                            handle_events().await;
                        }
                    }
                    Err(error) => {
                        tracing::warn!(%error, "BLE handler unavailable; plugin remains disabled");
                    }
                }
            });
            Ok(())
        })
        .build()
}

/// Returns the BLE handler to use blec from rust.
/// # Errors
/// Returns an error if the handler is not initialized.
pub fn get_handler() -> error::Result<&'static Handler> {
    let handler = HANDLER.get().ok_or(error::Error::HandlerNotInitialized)?;
    Ok(handler)
}

/// Checks if the app has the necessary permissions to use BLE.
/// # Errors
/// Returns an error if calling the android plugin fails.
pub fn check_permissions() -> Result<bool, Error> {
    #[cfg(target_os = "android")]
    return Ok(android::check_permissions()?);
    #[cfg(not(target_os = "android"))]
    return Ok(true);
}

async fn handle_events() {
    let handler = get_handler().expect("failed to get handler");
    let stream = handler
        .get_event_stream()
        .await
        .expect("failed to get event stream");
    stream
        .for_each(|event| async {
            handler
                .handle_event(event)
                .await
                .expect("failed to handle event");
        })
        .await;
}
