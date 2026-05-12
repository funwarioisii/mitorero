---
name: mitorero
description: Mitorero のセットアップ、起動、テスト、MCP 接続を行うときに使うスキル。Tauri React アプリ、ローカル SQLite 保存、desktop app 内蔵の Streamable HTTP MCP endpoint を扱う。
---

# Mitorero

Mitorero は macOS ローカル専用・1人用の Kanban desktop app。Cloud 同期、
ユーザー管理、workspace、共有、remote storage は持たない。MCP server は
desktop app に内蔵されており、app が起動している間だけ使える。

## プロジェクト構成

- Frontend: React + TypeScript + Vite
- Desktop shell: Tauri v2
- Backend/data: Rust + SQLite
- MCP transport: Streamable HTTP `http://127.0.0.1:46327/mcp`
- Kanban model: board は 1 つだけ、列は `todo`, `doing`, `done` 固定
- Card fields: `id`, `title`, `description`, `status`, `position`, `depends_on_ids`, `blocked_by_ids`, `created_at`, `updated_at`
- 依存関係: `card_dependencies` table で「この Card が依存している Card」を保持する。
  `blocked_by_ids` は `card_dependencies` から逆向きに算出する。

重要なファイル:

- `src/App.tsx`: Kanban UI と drag/drop
- `src-tauri/src/db.rs`: SQLite schema と Card 操作
- `src-tauri/src/tauri_commands.rs`: UI から呼ぶ Tauri commands
- `src-tauri/src/mcp.rs`: desktop app 内蔵 MCP HTTP endpoint と tools
- `src-tauri/tauri.conf.json`: Tauri app 設定

## セットアップ

リポジトリ root で実行する:

```sh
pnpm install
```

Rust dependencies が未取得の場合は、初回の Rust build/test 時に `cargo` が取得する。

## Desktop App を起動する

```sh
pnpm tauri dev
```

期待する状態:

- Vite が `http://localhost:1420/` で起動する。
- Tauri が `mitorero` binary を起動する。
- Desktop window が開く。
- 内蔵 MCP endpoint が `http://127.0.0.1:46327/mcp` で listen する。

もし `cargo run` が binary を選べないというエラーを出す場合は、
`src-tauri/Cargo.toml` に次があるか確認する:

```toml
default-run = "mitorero"
```

## MCP の使い方

MCP は desktop app が起動中のときだけ使える。Streamable HTTP 対応の MCP client
には次の URL を設定する:

```txt
http://127.0.0.1:46327/mcp
```

利用可能 tools:

- `list_cards`
- `create_card`
- `update_card`
- `delete_card`
- `move_card`
- `set_card_dependencies`

Endpoint の smoke test:

```sh
curl -sS -X POST http://127.0.0.1:46327/mcp \
  -H 'Content-Type: application/json' \
  -H 'Accept: application/json, text/event-stream' \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_cards","arguments":{}}}'
```

期待する response shape:

```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": {
    "content": [{ "type": "text", "text": "..." }],
    "structuredContent": []
  }
}
```

MCP 経由で Card を作る例:

```sh
curl -sS -X POST http://127.0.0.1:46327/mcp \
  -H 'Content-Type: application/json' \
  -H 'Accept: application/json, text/event-stream' \
  -d '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"create_card","arguments":{"title":"Created from MCP","status":"todo"}}}'
```

その後 desktop UI で refresh すると Card が見える。

依存関係を設定する例:

```sh
curl -sS -X POST http://127.0.0.1:46327/mcp \
  -H 'Content-Type: application/json' \
  -H 'Accept: application/json, text/event-stream' \
  -d '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"set_card_dependencies","arguments":{"id":"CARD_ID","depends_on_ids":["BLOCKER_CARD_ID"]}}}'
```

`set_card_dependencies` は対象 Card の依存先を丸ごと置き換える。空配列を渡すと依存なしになる。

## 検証

変更を返す前に、最低限これを実行する:

```sh
pnpm build
cargo test --manifest-path src-tauri/Cargo.toml
pnpm tauri build --debug --bundles app
```

ローカル開発の確認では `--bundles app` を使う。通常の開発では DMG bundling までは不要。

## 保守方針

- MCP tool の挙動は `src-tauri/src/db.rs` の DB layer を通す。MCP layer に保存ロジックを重複させない。
- この app は local-only のままにする。user、workspace、auth、sync、cloud、sharing の抽象化を追加しない。
- `status` は明示的な仕様変更がない限り `todo`, `doing`, `done` の 3 つだけにする。
- Card 移動後は、各列の `position` が連番に正規化される状態を維持する。
- タスク依存関係は `card_dependencies` を通す。`depends_on_ids` は「この Card が依存している Card ID」の配列。
- `blocked_by_ids` は「この Card に依存している Card ID」の配列。保存値ではなく DB layer が返す派生値として扱う。
- 自己依存と循環依存を許可しない。依存ロジックは DB layer で検証する。
- MCP は必ず `127.0.0.1` に bind する。外部 network interface に公開しない。
