# Security

This tool reads local agent transcripts, which may contain credentials, private source code, and personal data. It is designed for a single-user workstation.

- The database is created with `0600` permissions; the data directory is `0700`.
- The server is stdio-only and makes no network requests.
- Redaction runs before text reaches SQLite or FTS, but it is pattern-based, not a guarantee.

Please report vulnerabilities through GitHub's private vulnerability reporting on this repository. Do not open a public issue containing real transcripts or secrets.
