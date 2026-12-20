//! Where the iced GUI's log goes (spec 017 T026, row 85).
//!
//! Lines go to the console redacted ([`photon_native::logging`], constitution IV) and, when
//! the run sets `OTEL_EXPORTER_OTLP_ENDPOINT`, to the same opt-in OTLP export Bevy uses
//! ([`photon_native::otlp`]). [`Logging::endpoint`] is what the telemetry settings page shows
//! through `SettingsApi::show_telemetry`.

use elementium_types::CorrelationId;
use photon_native::logging::redacting_layer;
use photon_native::otlp::{self, Otlp};
use tracing::Subscriber;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::{EnvFilter, filter::ParseError};

/// The filter when `RUST_LOG` names none. The renderer is chatty below warn.
pub const DEFAULT_FILTER: &str = "info,wgpu=warn,naga=warn,cosmic_text=warn";

/// The running log. Keep it for the life of the process: dropping it flushes and stops the
/// export.
#[derive(Debug, Default)]
pub struct Logging {
    otlp: Option<Otlp>,
}

impl Logging {
    /// Where this run sends telemetry, or `None` when it sends none.
    #[must_use]
    pub fn endpoint(&self) -> Option<&str> {
        self.otlp.as_ref().map(Otlp::endpoint)
    }
}

/// The subscriber: `filter` (`EnvFilter` syntax), then `otlp`'s layers when there is an
/// export, then the redacted console in `console`.
///
/// # Errors
/// [`ParseError`] when `filter` does not parse.
pub fn subscriber<W>(
    filter: &str,
    otlp: Option<&Otlp>,
    console: W,
) -> Result<impl Subscriber + for<'a> LookupSpan<'a> + Send + Sync, ParseError>
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    let filter = EnvFilter::try_new(filter)?;
    Ok(tracing_subscriber::registry()
        .with(filter)
        .with(otlp.map(Otlp::layers))
        .with(redacting_layer(console)))
}

/// Start logging for the whole process, to stderr and, when the environment asks, to OTLP.
/// `RUST_LOG` overrides [`DEFAULT_FILTER`]; one that does not parse falls back to it.
#[must_use]
pub fn start() -> Logging {
    let correlation_id = CorrelationId::new();
    let (otlp, otlp_error) = match otlp::start(&correlation_id) {
        Ok(otlp) => (otlp, None),
        Err(error) => (None, Some(error)),
    };
    let asked = std::env::var("RUST_LOG").ok();
    let filter = asked.as_deref().unwrap_or(DEFAULT_FILTER);
    let installed = match subscriber(filter, otlp.as_ref(), std::io::stderr) {
        Ok(subscriber) => tracing::subscriber::set_global_default(subscriber),
        Err(error) => {
            eprintln!(
                "photon-iced: RUST_LOG {filter:?} is not valid ({error}); using {DEFAULT_FILTER:?}"
            );
            subscriber(DEFAULT_FILTER, otlp.as_ref(), std::io::stderr)
                .map_or(Ok(()), tracing::subscriber::set_global_default)
        }
    };
    if let Err(error) = installed {
        eprintln!("photon-iced: logging was already set up: {error}");
    }
    tracing::info!(%correlation_id, "logging started");
    if let Some(error) = otlp_error {
        tracing::warn!(%error, "OTLP export is off: the exporter could not be built");
    }
    if let Some(otlp) = &otlp {
        tracing::info!(endpoint = %otlp.endpoint(), "OTLP export on (http/protobuf)");
        if let Some(asked) = otlp::unsupported_protocol() {
            tracing::warn!(
                asked,
                "OTEL_EXPORTER_OTLP_PROTOCOL is not supported; using http/protobuf"
            );
        }
    }
    Logging { otlp }
}
