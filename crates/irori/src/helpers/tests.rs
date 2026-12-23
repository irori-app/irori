use super::*;

#[test]
fn log_filter_always_disables_nested_comet_targets() {
    use tracing_subscriber::Layer as _;
    use tracing_subscriber::layer::SubscriberExt as _;

    let filter = log_filter_from(
        "info",
        Some("debug,comet=trace,comet::api::gog::users=trace,comet[req]=debug"),
    );
    let subscriber = tracing_subscriber::registry().with(
        tracing_subscriber::fmt::layer()
            .with_writer(std::io::sink)
            .with_filter(filter),
    );
    let _guard = tracing::subscriber::set_default(subscriber);
    assert!(
        !tracing::enabled!(target: "comet::api::gog::users", tracing::Level::ERROR),
        "nested comet::* ERROR events must be suppressed even with explicit IRORI_LOG target"
    );
    assert!(
        !tracing::enabled!(target: "comet::api::gog::users", tracing::Level::TRACE),
        "nested comet::* TRACE events must be suppressed even with explicit IRORI_LOG target"
    );
    assert!(
        tracing::enabled!(target: "irori::helpers", tracing::Level::DEBUG),
        "non-comet DEBUG events from IRORI_LOG remain enabled"
    );
    drop(_guard);

    let only_comet = log_filter_from("info", Some("comet::api=trace"));
    let subscriber = tracing_subscriber::registry().with(
        tracing_subscriber::fmt::layer()
            .with_writer(std::io::sink)
            .with_filter(only_comet),
    );
    let _guard = tracing::subscriber::set_default(subscriber);
    assert!(
        !tracing::enabled!(target: "comet::api", tracing::Level::ERROR),
        "comet-only IRORI_LOG must still suppress comet::api"
    );
    assert!(
        tracing::enabled!(target: "irori::helpers", tracing::Level::INFO),
        "comet-only IRORI_LOG falls back to default INFO level"
    );
}
