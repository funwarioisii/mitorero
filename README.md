# Mitorero

Local-only Kanban desktop app for one person, with MCP access to the same cards.
Cards can depend on other cards, and those dependencies are stored locally in SQLite.
Card responses include both `depends_on_ids` and derived `blocked_by_ids`.

## Stack

- Tauri v2
- React + TypeScript + Vite
- SQLite
- Streamable HTTP MCP server embedded in the desktop app

## Development

```sh
pnpm install
pnpm tauri dev
```

Run Rust tests:

```sh
cargo test --manifest-path src-tauri/Cargo.toml
```

## MCP

The desktop app starts a local MCP endpoint while it is running:

```txt
http://127.0.0.1:46327/mcp
```

Configure MCP clients that support Streamable HTTP to use that URL. The endpoint only binds to
`127.0.0.1`, so it is available only on the local Mac while Mitorero is open.

Available tools:

- `list_cards`
- `create_card`
- `update_card`
- `delete_card`
- `move_card`
- `set_card_dependencies`

`set_card_dependencies` replaces the dependency list for a card:

```json
{
  "id": "CARD_ID",
  "depends_on_ids": ["BLOCKER_CARD_ID"]
}
```

Self-dependencies and dependency cycles are rejected.

The app is intentionally local-only. It has no cloud sync, user accounts, workspaces, sharing, or remote storage.
