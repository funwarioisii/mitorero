---
name: mitorero
description: Mitorero (ローカル Kanban app) を使うときのスキル。app 起動の確認、内蔵 MCP endpoint 経由での card 操作、依存関係の編集を扱う。開発者向け情報は CLAUDE.md にある。
---

# Mitorero

Mitorero は macOS ローカル専用・1人用の Kanban desktop app。Cloud 同期、user 管理、workspace、共有、remote storage は持たない。MCP server は desktop app に内蔵されており、app が起動している間だけ使える。

このスキルは Mitorero を「使う」ためのもの。Mitorero の開発 (build / test / install) については CLAUDE.md を参照する。

## 前提

- Mitorero が `/Applications/Mitorero.app` に install 済みであること。
- Mitorero が起動していること。

起動していない場合は Finder か Spotlight から `Mitorero.app` を開く。起動すると内蔵 MCP endpoint が `127.0.0.1:46327` で listen を始める。

## Card のデータ構造

Card が持つフィールド:

- `id`, `title`, `description`, `status`, `position`
- `depends_on_ids`: この Card が依存している Card の ID 配列
- `blocked_by_ids`: この Card に依存している Card の ID 配列 (派生値)
- `created_at`, `updated_at`

`status` は `todo`, `doing`, `done` の 3 つだけ。自己依存と循環依存は reject される。

## MCP の使い方

Streamable HTTP 対応の MCP client に次の URL を設定する:

```txt
http://127.0.0.1:46327/mcp
```

Endpoint は `127.0.0.1` だけに bind しているため、Mitorero が起動しているこの Mac からしか触れない。

利用可能 tools:

- `list_cards`
- `create_card`
- `update_card`
- `delete_card`
- `move_card`
- `set_card_dependencies`

### Endpoint の smoke test (list_cards)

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

### Card を作る

```sh
curl -sS -X POST http://127.0.0.1:46327/mcp \
  -H 'Content-Type: application/json' \
  -H 'Accept: application/json, text/event-stream' \
  -d '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"create_card","arguments":{"title":"Created from MCP","status":"todo"}}}'
```

その後 desktop UI で refresh すると Card が見える。

### 依存関係を設定する

```sh
curl -sS -X POST http://127.0.0.1:46327/mcp \
  -H 'Content-Type: application/json' \
  -H 'Accept: application/json, text/event-stream' \
  -d '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"set_card_dependencies","arguments":{"id":"CARD_ID","depends_on_ids":["BLOCKER_CARD_ID"]}}}'
```

`set_card_dependencies` は対象 Card の依存先を丸ごと置き換える。空配列を渡すと依存なしになる。
