# リモコンのボタンを記録して再生する

[README の試し方](../README.md) を終えたら、同じ `bto-ir` ディレクトリから進めます。Linux PC、ADIR01P、記録したいリモコンを用意します。USB 通信には Linux の hidraw を使います。libusb のインストールは不要です。

## 1. 接続を確認する

ADIR01P を接続して、一般ユーザーで次を実行します。`device list` は候補を表示し、`device check` は機器を開いて識別情報と HID レポート記述子を確認します。どちらも赤外線は送りません。

```sh
cargo run --locked -- device list
cargo run --locked -- device check
```

**`Identity:  OK` が表示されたら、手順2へ進めます。**

| 状況 | 確認すること |
| --- | --- |
| 対応デバイスが表示されない | 接続し直して `device list` を再実行します。対象は USB ID `22ea:003a` のインターフェース3です。 |
| 複数台が表示される | 使う機器の絶対パスを各コマンドで指定します。例は `cargo run --locked -- --device /dev/hidraw2 device check` です。 |
| 読み書きの権限がない | 下のアクセス権の設定を確認します。 |
| 「使用中です」と表示される | 同じ機器を開いているプログラムを確認します。今回の操作は待機せずに終了し、後から自動実行されることもありません。 |

ファームウェアのバージョンを機器に問い合わせる場合は `cargo run --locked -- device info` を使います。

### 複数のプログラムで使う場合

バージョン 0.2.1 から、機器を開くときに Linux の `flock` で排他ロックを取得します。パスや実行ユーザーが違っても、同じデバイスファイルを開く対応版同士で有効です。旧版やロックを使わないプログラムとの同時操作は防げません。各プログラムが呼び出す版は `bto-ir --version` で確認してください。

学習には受信開始から読み出しまで機器を保持する `capture record` をおすすめします。`capture start`、`stop`、`read` を別々に実行すると、コマンドの間はロックが外れます。Rust では同じ `Device` を保持し、操作が終わったら解放してください。`device check` の終了後に続く操作の予約はできません。`device list` と `send --dry-run` はロックを取りません。

### アクセス権が必要な場合

udev とログインセッションによるデバイス権限管理を使っている場合は、[同梱のルール](../60-bto-ir.rules) を確認します。以下はシステムにルールを追加する操作です。同名ファイルが既にあれば上書きするので、先に内容を確認してください。

```sh
sudo install -m 0644 60-bto-ir.rules /etc/udev/rules.d/
sudo udevadm control --reload-rules
```

USB 機器を接続し直し、一般ユーザーで手順1をやり直します。常駐サービスにはサービス用アカウントの権限設定が別途必要です。

## 2. ボタンを1回押して保存する

下の例では、実行するたびに `captures/` の下に新しいフォルダを作ります。同じターミナルで、最後の再生まで進めてください。

```sh
mkdir -p captures &&
capture_dir=$(mktemp -d captures/button.XXXXXX) &&
cargo run --locked -- capture record --duration 3 \
  --format json --output "$capture_dir/button.json" &&
cargo run --locked -- send raw --dry-run --file "$capture_dir/button.json"
```

「受信中です」と出たら、3秒以内に受光部にリモコンを向けてボタンを1度押します。記録が完了すると、最後の行が信号を送らずに保存内容を検査します。

**`pulse_count` が正の数であることを確認します。** 0組だったり、空のデータというエラーが出たりした場合は、向きや押すタイミングを変えてこの手順をやり直します。件数だけでは、狙った信号が正しく記録されたかまでは分かりません。

ファイルには受信時の周波数設定も保存されます。同名ファイルに再度書き込むと上書きされます。保存した信号は機器の操作に使えるため、取り扱いに注意してください。リポジトリ直下の `captures/` は Git の追跡対象から外しています。

## 3. 実際に再生する

**ここで初めて赤外線を送ります。** 手順2が成功し、操作する家電とその動作を確認できた場合だけ、次の1行を実行してください。

```sh
cargo run --locked -- send raw --file "${capture_dir:?}/button.json"
```

他の入力形式は [コードと信号データの使い分け](formats.md) にまとめています。
