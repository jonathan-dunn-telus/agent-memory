# MCP server

`agent-memory install` registers the server automatically using each harness's native command. This page covers manual registration and the exposed tools.

## Manual registration

```bash
# Claude Code
claude mcp add --scope user agent-memory -- agent-memory mcp

# Codex
codex mcp add agent-memory -- agent-memory mcp

# OpenCode
opencode mcp add --global agent-memory -- agent-memory mcp
```

omp (`~/.omp/agent/mcp.json`), pi (`~/.pi/agent/mcp.json`), Gemini CLI (`~/.gemini/settings.json`), and Antigravity (`~/.gemini/config/mcp_config.json`) use the same `mcpServers` shape:

```json
{
  "mcpServers": {
    "agent-memory": {
      "command": "/absolute/path/to/agent-memory",
      "args": ["mcp"]
    }
  }
}
```

## Safe-mode tools

| Tool | Purpose |
|---|---|
| `search` | Weighted FTS5 across all sessions; returns snippets and read hints |
| `read` | Verbatim turn window with body, thinking, and tool output |
| `sessions` | Browse titles, dates, cwds, turn counts |
| `sql` | Read-only SELECT over `sessions` and `turns` |
| `refresh` | Run an incremental import now |

The server sends instructions telling the agent to search before asking the user to repeat prior context.

## Raw-mode tools

```bash
agent-memory --raw mcp
```

Tools: `list`, `search`, `read`, `query`, `refresh`. This exposes the per-session/global-index semantics used by the benchmark. It is not registered by `agent-memory install`; register it separately if needed.
