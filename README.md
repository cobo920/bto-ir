# bto-ir

Linuxからビット・トレード・ワンの[USB赤外線リモコンアドバンス（ADIR01P）](https://bit-trade-one.co.jp/product/module/adir01p/)を使うための、非公式のRustライブラリとコマンドラインツールです。手元のリモコンから信号を学習して再生したり、別のプログラムで作った波形を送信したりできます。

USB機器が手元になくても、入力の検証と波形の変換を試せます。以下のコードと波形は動作を説明するために作った例です。

## まずは送信せずに試す

LinuxとRust 1.85以降が必要です。USBとの通信にはLinuxのhidrawを使うため、libusbのインストールは不要です。ソースのルートで次を実行します。

```sh
cargo build --release --locked
./target/release/bto-ir send code --format nec A1B2C3D4 --dry-run
```

`--dry-run` を付けるとUSB機器を開かず、変換結果の概要をJSONで表示します。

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

以降は `cargo install --path . --locked` でインストールした場合のコマンド名を使います。インストールしない場合は `bto-ir` を `./target/release/bto-ir` に読み替えてください。

## 送るデータを選ぶ

| 手元にあるもの | コマンド | 入力 |
| --- | --- | --- |
| 方式が分かっている16進コード | `send code` | `--format aeha`、`nec`、`sony`、`mitsubishi` のいずれかとコード |
| 発光・消灯時間のペア | `send timings` | マイクロ秒単位のJSON |
| この機器で学習した信号 | `send raw` | タイマーカウントを記録したJSONまたは旧C版のバイト列 |

**いずれも `--dry-run` を外すと実際に赤外線を送ります。** 送信する信号と対象機器を事前に確認してください。

### 発光時間から波形を作る

`pulses_us` には発光時間と消灯時間をマイクロ秒で指定します。次の例では合計2,555マイクロ秒、2組の波形を変換します。

```sh
bto-ir send timings --dry-run <<'JSON'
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
bto-ir send raw --dry-run <<'JSON'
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

## 実機で学習して再生する

### 1. アクセス権を設定する

udevとログインセッションのデバイス権限管理を利用する環境では、同梱の[udevルール](60-bto-ir.rules)を確認してから配置します。対象はUSB ID `22ea:003a` のインターフェース3です。

```sh
sudo install -m 0644 60-bto-ir.rules /etc/udev/rules.d/
sudo udevadm control --reload-rules
```

USB機器を接続し直して、以降は一般ユーザーで実行します。常駐サービスで使う場合は、サービス用アカウントのデバイス権限を別途設定してください。

### 2. 接続を確認する

```sh
bto-ir device list
bto-ir device check
```

`device check` はデバイスを開き、識別情報とHIDレポート記述子を照合します。機器へのコマンド送信はありません。ファームウェアのバージョンも問い合わせる場合は `device info` を使います。

複数台を接続している場合は、一覧に表示された絶対パスを各コマンドで指定してください。たとえば一覧に `/dev/hidraw2` があれば `bto-ir --device /dev/hidraw2 device check` となります。

### 3. リモコンのボタンを1度押す

次のコマンドは3秒間受信し、その結果を保存します。「受信中です」と表示されたら受光部にリモコンを向けてボタンを押してください。保存先に同名ファイルがあると上書きするため、別の信号を記録するときはファイル名を変えてください。

```sh
mkdir -p captures
bto-ir capture record --duration 3 --format json --output captures/button.json
bto-ir send raw --file captures/button.json --dry-run
```

`capture record` で指定した周波数はJSONにも記録されます。保存したファイルは機器の操作に使えるため、公開する前に内容を確認してください。リポジトリ直下の `captures/` はGitの追跡対象から除外しています。

### 4. 自分で記録した信号を再生する

受信先の機器を確認し、実際に動作させてよいときだけ次を実行します。

```sh
bto-ir send raw --file captures/button.json
```

## Rustから使う

[ライブラリの入口](src/lib.rs)では、接続した1台を開く `Device::open()` と、パスで選択する `Device::open_path(...)` を提供しています。送信には `send_code`、`send_raw`、`send_timings` を使います。

通信部分を差し替えたい場合は `Transport` を実装して `Controller` に渡せます。[サンプル](examples/send_timings.rs)はUSBを使わず、波形データの転送と送信開始の2つの要求を16進数で表示します。実機なしでテストも実行できます。

```sh
cargo run --locked --example send_timings
cargo test --locked
```

## ライセンスと来歴

本プロジェクトの Rust 実装と自作の文書には[Assembly Desk License](LICENSE-ADL)を適用しています。旧C版のUSB処理に関する[MIT License](LICENSE-MIT)の表示も収録しています。各実装の関係と著作権表示は[NOTICE.md](NOTICE.md)にまとめました。
