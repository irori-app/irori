//! Global allocator configuration for the `irori` desktop binary.
//!
//! Uses `mimalloc` by default to reduce allocation latency and heap
//! fragmentation across GPUI frame updates and catalog parsing. Disable the
//! `mimalloc` Cargo feature (`--no-default-features`) when profiling with
//! `heaptrack` or sanitizers that intercept the system allocator.

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;
