# コードと信号データの使い分け

[README](../README.md) と同じく、Linux 上で `bto-ir` ディレクトリから実行します。ここで使うコードと波形は説明用です。いずれの例も USB 機器を開きません。

## どの形式で送るか

| 手元にあるもの | コマンド | 入力 |
| --- | --- | --- |
| 方式が分かっている16進コード | `send code` | `--format aeha`、`nec`、`sony`、`mitsubishi` のいずれかとコード |
| 発光・消灯時間のペア | `send timings` | マイクロ秒単位のJSON |
| この機器で学習した信号 | `send raw` | タイマーカウントを記録したJSONまたは旧C版のバイト列 |

**いずれも `--dry-run` を外すと実際に赤外線を送ります。** 送信する信号と対象機器を事前に確認してください。

### 16進コードを使う

```sh
cargo run --locked -- send code --dry-run --format nec A1B2C3D4
```

```json
{
  "code": "a1b2c3d4",
  "format": "NEC",
  "frequency_hz": 38000,
  "operation": "send-code",
  "pulse_count": 34,
  "repeat": 1
}
```

この例では4バイトのコードが32ビットに展開され、先頭と末尾の信号を加えて計34組になります。ここでの1パルスは発光と消灯の組です。各バイトは下位ビットから順に処理します。入力したコードの意味や家電側の反応は判定しません。

### 発光時間から波形を作る

`pulses_us` には発光時間と消灯時間をマイクロ秒で指定します。次の例では合計2,555マイクロ秒、2組の波形を変換します。

```sh
cargo run --locked -- send timings --dry-run <<'JSON'
{
  "format": "bto-ir-timings",
  "version": 1,
  "frequency_hz": 40000,
  "pulses_us": [[1010, 520], [315, 710]]
}
JSON
```

40,000 Hzでは1周期が25マイクロ秒です。最初の発光は1,010 ÷ 25 = 40.4なので40カウント、消灯は520 ÷ 25 = 20.8なので21カウントに丸めます。丸めると0になる正の値や、16ビットの範囲を超える値はエラーになります。

### 学習データを読み込む

上と同じ波形をカウントに変換した例です。発光・消灯の順にそれぞれ上位、下位の2バイトで表します。

```sh
cargo run --locked -- send raw --dry-run <<'JSON'
{
  "format": "bto-ir-raw",
  "version": 1,
  "frequency_hz": 40000,
  "data": [0, 40, 0, 21, 0, 13, 0, 28]
}
JSON
```

`send raw` と `send timings` は標準入力のほか、直接の引数や `--file` も受け付けます。周波数は `--frequency`、JSONの `frequency_hz`、既定の38,000 Hzの順に優先します。どちらも最大2,400組を扱えます。

25,000〜50,000 Hz は CLI が入力として受け付ける範囲です。[メーカーの製品仕様](https://bit-trade-one.co.jp/product/module/adir01p/) に記載の対応赤外線周波数は 38 kHz です。`--dry-run` では入力値と変換結果を確認でき、実機の出力周波数や他の設定での動作は確認できません。

[remote-ir](https://github.com/cobo920/remote-ir) が生成するのは `send timings` 用の波形です。[この機器で保存した JSON](device.md) は `send raw` で扱います。

## Rustから使う

[ライブラリの入口](../src/lib.rs)では、接続した1台を開く `Device::open()` と、パスで選択する `Device::open_path(...)` を提供しています。送信には `send_code`、`send_raw`、`send_timings` を使います。

通信部分を差し替えたい場合は `Transport` を実装して `Controller` に渡せます。[サンプル](../examples/send_timings.rs)はUSBを使わず、波形データの転送と送信開始の2つの要求を16進数で表示します。実機なしでテストも実行できます。

```sh
cargo run --locked --example send_timings
cargo test --locked
```

## 実行ファイルを使う場合

`cargo build --release --locked` で `./target/release/bto-ir` を作れます。インストールする場合は `cargo install --path . --locked` を使います。実行ファイルの場所が PATH にあれば、例の `cargo run --locked --` の部分を `bto-ir` に置き換えられます。
