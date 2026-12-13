# bto-ir

**リモコンの信号を記録し、Linux PC から再生できます。** [USB赤外線リモコンアドバンス（ADIR01P）](https://bit-trade-one.co.jp/product/module/adir01p/) 用の非公式ツールです。Rust ライブラリとしても使えます。

![記録時はリモコンの信号を ADIR01P で受けて bto-ir がファイルに保存。再生時はファイルを読み、同じ機器から家電へ送信](docs/flow.svg)

「冷房26℃」などの設定から信号を作るには [remote-ir](https://github.com/cobo920/remote-ir) を使います。

## USB 機器なしで試す

Linux で Git と [Rust](https://rust-lang.org/ja/tools/install/) 1.85 以降（Cargo を含む）を用意します。初回はネット接続が必要です。

**`--dry-run` を付けたまま**、例のコード `A1B2C3D4` を NEC 方式の信号に変換します。送信はしません。

```sh
git clone https://github.com/cobo920/bto-ir.git
cd bto-ir
cargo run --locked -- send code --dry-run --format nec A1B2C3D4
```

**`"pulse_count": 34` と表示されれば成功です。** 発光と休止を1組として、データの32組に先頭と末尾の各1組を足した数です。

## 次にやりたいこと

- [手元のリモコンを記録して再生する](docs/device.md) — ADIR01P の接続確認、アクセス権、ボタン1回分の保存と再生
- [手持ちのデータを変換する](docs/formats.md) — 16進のコード、発光と休止の長さ、保存した信号の使い分け
- [Rust から使う](docs/formats.md#rustから使う) — USB 機器を使わずに試せるサンプル

**`bto-ir send` で `--dry-run` を外すと実際に送信します。** コードの意味や家電の反応はツールには判別できません。

## ライセンスと来歴

自作のコード・文書・図は [MIT License](LICENSE) で配布します。参考にした Linux 用 C 版の [Assembly Desk License](LICENSE-ADL) と旧 USB 処理の [MIT License](LICENSE-MIT) も同梱しています。各部分の来歴と著作権表示は [NOTICE.md](NOTICE.md) をご覧ください。
