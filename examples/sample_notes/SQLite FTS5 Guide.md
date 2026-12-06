# SQLite FTS5 Guide

## WAL Mode and Pragmas
Enable `PRAGMA journal_mode=WAL` and `PRAGMA synchronous=NORMAL` for concurrent readers alongside a single writer without blocking queries.

## Query Sanitization
Strip or quote FTS5 operators (`AND`, `OR`, `NOT`, `*`, `:`) before passing user queries to `MATCH` so punctuation never triggers syntax errors.
