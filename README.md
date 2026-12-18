# mekuru

Slide compiler.

Markdown で書いたスライドを PDF・HTML・PNG・PPTX などに出力します。

[![mekuru で作ったスライドの例](docs/images/tour.png)](docs/tour.pdf)

機能の紹介スライド: [PDF](docs/tour.pdf)（ソースは [`examples/tour.md`](examples/tour.md)。Marp・Slidev・Typst との違いもここにあります）

- 実行ファイル 1 つで動きます。ビルドにも発表にも Node.js やブラウザのエンジン（Chromium）は要りません
- PDF は mekuru が直接書き出します。HTML はそのフォルダごと置けば発表できるページで、写真などの画像は隣の `<デッキ名>.assets/` に置きます（`--embed` なら画像も中に入れた 1 ファイル）
- 書くのは Markdown です。mekuru を持っていない人にも、ソースがそのまま読めます
- 数式は LaTeX 記法で書き、mekuru が OpenType MATH フォントで組みます
- はみ出し・図の要素の重なり・未知の属性・文字のコントラスト不足などを、ソースの位置を示して報告します
- 参照にラベルを付けると番号が自動で振られ、スライドの下に内容が並びます
- コードの行強調、段階表示（ステップ）、図（canvas）、callout、段組み、画像の回り込み、日本語の行分割・約物の詰め・和欧間のアキ
- テーマは `default`・`plain`・`paper`・`dark`・`github`・`lab` の 6 つ（`theme: github` のように指定）。TOML のファイルで自分のテーマも作れます
- `mekuru.toml` で、ディレクトリ以下のデッキに共通のテーマや設定を指定できます
- WASM のプラグインで部品を足せます（`::: qr`、`::: chart.bar` など）。ファイルや時計などは `mekuru.toml` で渡したものだけ使えます
- フォントを内蔵しているので、どの環境でも同じ見た目になります

## 試す

Nix があれば、インストールせずに試せます。

```sh
nix run github:petitstrawberry/mekuru -- new talk.md
nix run github:petitstrawberry/mekuru -- watch talk.md --html
```

ブラウザが開きます。`talk.md` を編集して保存すると表示が変わります。

## インストール

macOS の場合は Homebrew で入れられます。

```sh
brew install petitstrawberry/tap/mekuru
```

Linux・Windows の場合は、GitHub Releases からアーカイブをダウンロードして展開し、中にある実行ファイルを PATH の通ったディレクトリに置いてください。

- Linux（x86_64）: [`mekuru-x86_64-unknown-linux-musl.tar.xz`](https://github.com/petitstrawberry/mekuru/releases/latest/download/mekuru-x86_64-unknown-linux-musl.tar.xz)
- Linux（aarch64）: [`mekuru-aarch64-unknown-linux-musl.tar.xz`](https://github.com/petitstrawberry/mekuru/releases/latest/download/mekuru-aarch64-unknown-linux-musl.tar.xz)
- Windows（x86_64）: [`mekuru-x86_64-pc-windows-msvc.zip`](https://github.com/petitstrawberry/mekuru/releases/latest/download/mekuru-x86_64-pc-windows-msvc.zip)

ダウンロードしたファイルは展開できます。たとえば Linux（x86_64）なら次のとおりです。

```sh
tar -xJf mekuru-x86_64-unknown-linux-musl.tar.xz
# 中にある実行ファイル mekuru を、PATH の通ったディレクトリへ置く（例: ~/.local/bin/）
```

Windows の場合は zip を展開し、中にある `mekuru.exe` を PATH の通ったディレクトリへ置いてください。

macOS で Homebrew ではなくアーカイブを直接使う場合は、`mekuru-aarch64-apple-darwin.tar.xz`（Apple silicon）または `mekuru-x86_64-apple-darwin.tar.xz`（Intel）も GitHub Releases からダウンロードできます。ダウンロード直後の実行ファイルには quarantine 属性が付くことがあり、そのままでは実行できません。展開した実行ファイルに対して次を実行してください。

```sh
xattr -d com.apple.quarantine mekuru
```

Nix の場合は、この flake の `packages.default` を普段の方法（`nix profile`、home-manager、NixOS の設定など）でインストールしてください。

Cargo の場合（開発者向け、Rust 1.97 以降）:

```sh
cargo install --git https://github.com/petitstrawberry/mekuru
```

## Quick Start

```sh
mekuru new talk.md            # 新しいデッキを作る（--theme github などでテーマを指定）
mekuru theme lab > talk.toml  # 組み込みのテーマを書き出す（theme: ./talk.toml で使う）
mekuru watch talk.md --pdf    # PDF をビューワーで開き、保存するたびに作り直す
mekuru watch talk.md --html   # ブラウザで開き、保存するたびに更新する
```

`mekuru new` が書き出すファイルです。

```md
---
mekuru: 1
title: talk
theme: default
---

--- title

# talk

名前

---

## はじめに

- 箇条書きはこのように書きます
- 数式は $E = mc^2$ のように書けます
```

できあがったら書き出します。

```sh
mekuru build talk.md          # talk.md と同じフォルダに talk.pdf, talk.html, talk.layout.json
mekuru build talk.md --png    # png/talk-01-0.png, ...
mekuru build talk.md --pptx   # talk.pptx（PowerPoint の段落・箇条書き・表・数式で組む。ステップはアニメーション）
mekuru check talk.md          # 診断だけを表示
```

HTML は発表用のページです（写真などの画像は隣の `<デッキ名>.assets/`、`--embed` で 1 ファイル）。→ キーやクリックで進み、N キーで発表者ノートを表示します。

## ドキュメント

- [`docs/tour.pdf`](docs/tour.pdf): 機能を 1 スライドずつ紹介するサンプルです。ソースは [`examples/tour.md`](examples/tour.md) です。
- [`docs/reference.md`](docs/reference.md): 書き方と設定の一覧です。
- [`editors/vscode/`](editors/vscode/): VS Code 用の拡張機能です。mekuru の記法の色付けに加えて、補完・ヒント・エラー表示を行います（`mekuru lsp` に接続します）。

## 構成

ソースは次の順に変換されます。

```
Markdown → Semantic IR (sem.rs) → view tree (view.rs) → Layout IR (lir.rs) → PDF / SVG / HTML / PNG / JSON / PPTX
```

| ファイル | 役割 |
|:--|:--|
| `lib.rs` | ライブラリの入口。`Session` がデッキを組み、PDF・HTML・SVG・JSON と診断を返す（ファイルには書かない）。フォントとコンパイル済みのプラグインを次のビルドに持ち越す |
| `main.rs` / `watch.rs` | コマンド。ライブラリの結果をファイルに書き、表示する |
| `parse.rs` | Markdown の解析、ステップと参照番号の割り当て |
| `theme.rs` | レイアウトとコンポーネント |
| `theme_file.rs` / `themes/` | テーマファイル（TOML）の読み込みと、組み込みのテーマ |
| `project.rs` | `mekuru.toml` の探索と、テーマ・プラグインを名前で探す場所 |
| `plugin.rs` / `wit/` | WASM のプラグインの読み込みと実行。インターフェースは `wit/mekuru-plugin.wit` |
| `text.rs` | フォント、シェーピング、行分割 |
| `math/` | 数式の解析と組版 |
| `layout.rs` | 大きさと位置の決定 |
| `out_pdf.rs` / `out_svg.rs` / `out_json.rs` / `out_pptx.rs` | 出力 |
| `lint.rs` | 配置結果の検査 |

- 文字のシェーピングと行分割は一度だけ行い、すべての出力が同じグリフ位置を使います。
- PDF はタグ付き PDF です。数式ブロックには LaTeX のソースが代替テキストとして入ります。
- 使ったフォントのファイルはビルドのたびに表示され、`layout.json` にも記録されます。

## 未対応

数式番号と `\tag`、長いインライン数式の途中での改行、PPTX、両端揃え、ぶら下げ組み。

## ライセンス

MIT と Apache-2.0 のデュアルライセンスです（[`LICENSE-MIT`](LICENSE-MIT)、[`LICENSE-APACHE`](LICENSE-APACHE)）。どちらかを選んで利用できます。

内蔵フォントはそれぞれのライセンスに従います（[`fonts/README.md`](fonts/README.md)）。
