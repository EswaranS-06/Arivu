# Rust Async Notes

## Tokio Runtime Basics
Use `tokio::task::spawn_blocking` for CPU-bound work such as ONNX inference or synchronous SQLite calls so worker threads stay responsive for network I/O.

## Channels and Backpressure
Prefer bounded `tokio::sync::mpsc::channel` with an explicit capacity instead of unbounded channels to prevent memory growth under bursty traffic.
