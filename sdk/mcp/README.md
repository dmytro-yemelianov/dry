# `@dry/mcp` — DryMachina Model Context Protocol (MCP) Server

[![License: BUSL-1.1](https://img.shields.io/badge/License-BUSL--1.1-blue.svg)](../../LICENSE)

Model Context Protocol (MCP) server that connects LLM coding assistants (Claude Desktop, Cursor, Goose, Copilot) to a few DryMachina helpers. The server does not run the Dry engine.

---

## 1. Quickstart

### Installation & Build
The package is not published. Build it from a checkout of this repository.

```bash
cd sdk/mcp
npm ci
npm run build
```

### Configuration (Claude Desktop / Cursor)
Add to your `claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "dry": {
      "command": "node",
      "args": ["/path/to/dry/sdk/mcp/dist/index.js"]
    }
  }
}
```

---

## 2. Available MCP Tools

- `dry_list_machines`: Lists the machine envelopes the check knows.
- `dry_verify_safety`: A partial check. It can reject a file (`is_machine_safe: false`), but never reports one as
  safe (`null`). It does not read `G91`, `G92`, `G20`, `M83`, unspaced words or arc paths (#402). Use
  `dry review-gcode`.
- `dry_generate_toolpath`: Generates a vase-like test path. The output is not verified.
- `dry_generate_macro`: Disabled. The purge line had wrong E values and the others produced no motion (#402).
- `dry_generate_pocket`: Disabled, because it cut outside the pocket (#402). Use `dry generate pocket`.
- `dry_generate_lathe`: CNC lathe facing and OD turning G-code. Not verified.

---

## License

Licensed under the **Business Source License 1.1 (BUSL-1.1)**. The DryMachina v0.11.0
terms convert to MIT on 2030-09-06; see [LICENSE](../../LICENSE).
