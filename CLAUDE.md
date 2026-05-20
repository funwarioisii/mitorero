# CLAUDE.md

Mitorero の開発に関するガイド。build / test / install / 保守方針を扱う。

Mitorero を「使う」だけ (MCP 経由で card を操作する等) の情報は SKILL.md にある。

## Stack

- Frontend: React + TypeScript + Vite
- Desktop shell: Tauri v2
- Backend / data: Rust + SQLite
- MCP transport: Streamable HTTP `http://127.0.0.1:46327/mcp`
- Kanban model: board は 1 つだけ、列は `todo`, `doing`, `done` 固定

## 重要なファイル

- `src/App.tsx`: Kanban UI と drag/drop、依存関係 tree 表示
- `src-tauri/src/db.rs`: SQLite schema と Card 操作 (依存検証もここ)
- `src-tauri/src/tauri_commands.rs`: UI から呼ぶ Tauri commands
- `src-tauri/src/mcp.rs`: desktop app 内蔵 MCP HTTP endpoint と tools
- `src-tauri/tauri.conf.json`: Tauri app 設定
- `mise.toml`: 開発タスク (`build`, `install-app`)

## セットアップ

```sh
pnpm install
```

Rust dependencies は初回の `cargo` 実行時に取得される。tool chain は `mise.toml` の `[tools]` に従う。

## 開発時の起動

```sh
pnpm tauri dev
```

期待する状態:

- Vite が `http://localhost:1420/` で起動する。
- Tauri が `mitorero` binary を起動する。
- Desktop window が開く。
- 内蔵 MCP endpoint が `http://127.0.0.1:46327/mcp` で listen する。

`cargo run` が binary を選べないというエラーを出す場合は、`src-tauri/Cargo.toml` に `default-run = "mitorero"` があるか確認する。

## 検証

変更を返す前に最低限これを実行する:

```sh
mise run build
```

これは次の 3 つを順に実行する:

- `pnpm build` (frontend type check + build)
- `cargo test --manifest-path src-tauri/Cargo.toml` (Rust unit test)
- `pnpm tauri build --debug --bundles app` (Tauri app bundle が組めることを確認)

ローカル開発の確認では `--bundles app` で十分。DMG bundling は通常不要。

## /Applications に install する

release build を `/Applications/Mitorero.app` に置く:

```sh
mise run install-app
```

これは `pnpm tauri build --bundles app` の release artifact を `cp -R` で配置する。既存の `/Applications/Mitorero.app` は `rm -rf` で上書きされる。

## Kanban / 依存関係モデル

- Card fields: `id`, `title`, `description`, `status`, `position`, `depends_on_ids`, `blocked_by_ids`, `created_at`, `updated_at`
- 依存関係は `card_dependencies` table で「この Card が依存している Card」(`depends_on_card_id`) を保持する。
- `blocked_by_ids` は `card_dependencies` から逆向きに算出する派生値。DB layer が返す。
- UI の依存 tree は連結成分を root から辿って tree 状に表示する (`src/App.tsx` の `DependencyTree`)。

## 保守方針

- MCP tool の挙動は `src-tauri/src/db.rs` の DB layer を通す。MCP layer に保存ロジックを重複させない。
- この app は local-only のままにする。user、workspace、auth、sync、cloud、sharing の抽象化を追加しない。
- `status` は明示的な仕様変更がない限り `todo`, `doing`, `done` の 3 つだけにする。
- Card 移動後は、各列の `position` が連番に正規化される状態を維持する。
- タスク依存関係は `card_dependencies` を通す。`depends_on_ids` は「この Card が依存している Card ID」の配列。
- `blocked_by_ids` は「この Card に依存している Card ID」の配列。保存値ではなく DB layer が返す派生値として扱う。
- 自己依存と循環依存を許可しない。依存ロジックは DB layer で検証する。
- MCP は必ず `127.0.0.1` に bind する。外部 network interface に公開しない。
