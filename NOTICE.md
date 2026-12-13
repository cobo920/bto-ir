# bto-ir の来歴と著作権表示

## ライセンスの適用範囲

cobo920 が著作権を持つコード・文書・図は [MIT License](LICENSE) で配布します。第三者の著作物には、それぞれの許諾条件が適用されます。

- Linux 用 C 版に付属する [Assembly Desk License](LICENSE-ADL) の「当サイト」は、株式会社ビット・トレード・ワンの [Assembly Desk](https://bit-trade-one.co.jp/adl/) を指します。
- [LICENSE-MIT](LICENSE-MIT) は、旧 C 版の USB 処理に関する Kazunori Kojima 氏の許諾文です。

## USBプロトコルと赤外線のタイミング

`bto-ir` の USB コマンドと赤外線のタイミングを Rust で実装する際に直接参考にしたのは、Linux で使える C 版の `bto_advanced_USBIR_cmd` です。

C 版の配布資料によると、ビット・トレード・ワンの USB 赤外線リモコンアドバンス用 C# ライブラリ
`USB_IR_Remote_Controller_Advance_Library_v4.1.0.0` を、disklessfun 氏がCに移植し、
コマンドラインから使えるようにしたものが `bto_advanced_USBIR_cmd` です。
この由来は[ビット・トレード・ワンのサイトで配布されているC版 Ver.1.0.1](https://bit-trade-one.co.jp/wp/wp-content/uploads/mydownloads/bto_advanced_USBIR_cmd101.zip) の `README.txt` と `bto_advanced_USBIR_cmd.c` の冒頭に記載されています。

メーカーの[ライブラリ資料 R02](https://bit-trade-one.co.jp/wp/wp-content/uploads/2014/03/USB_IR_Remote_Controller_Advance_LIBRARY_r02.pdf) の改訂履歴にも v4.1.0.0 の記載があります。C# 版は C 版の移植元として記載しています。Rust 版はこのライブラリを同梱せず、実行時にも使用しません。

開発時に手元にあった C 版には 1.0.2 の表示と追加の改修がありました。公開時には、以下の定数や形式をメーカーのサイトで配布されている 1.0.1 とも照合しました。
[プロトコル処理](src/protocol.rs)は、4方式のタイミング定数、各バイトのビット順、
1回に最大14組のパルスを送るデータ分割、USBコマンドの形式を引き継いでいます。
マイクロ秒単位の波形入力や [Linuxのhidrawを使う通信処理](src/hidraw.rs)はRust版で実装しています。

C版の著作権表示と、同梱されていた [Assembly Desk Licenseの全文](LICENSE-ADL)にある表示を以下に示します。

```text
Copyright (C) 2015   Bit Trade One, LTD.
Copyright(c) 2010 株式会社ビット・トレード・ワン
```

## 旧C版のUSBデバイス処理

`bto_advanced_USBIR_cmd` の `README.txt` には、USBデバイスを開閉する
`open_device` と `close_device` が、kjmkznr 氏の `bto_ir_cmd` に由来すると記載されています。
この部分について、C版に同梱されていた [MIT Licenseの全文](LICENSE-MIT)と著作権表示を保持しています。

```text
Copyright (c) 2013 Kazunori Kojima
```

## 信号の表し方

追加機能として波形の時間を直接指定する `send timings` を検討した際は、[Arduino-IRremote が説明する信号の表し方](https://github.com/Arduino-IRremote/Arduino-IRremote/blob/5bb595b2615e1d7abeab2b10fb5f29c6cba04e06/README.md#3-ways-to-specify-an-ir-code) や、[IRremoteESP8266 の複数区間の例](https://github.com/crankyoldgit/IRremoteESP8266/blob/1e2f0f3ef0a93cbf2a8ddb2e95130f8f4c584b3f/src/ir_Panasonic.cpp#L183-L199) を参照しました。両ライブラリのソースは同梱していません。

## 関連資料

- [ビット・トレード・ワンの公開資料](https://bit-trade-one.co.jp/assemblydeskfiles/hobby/)
- [USB赤外線リモコンアドバンスの製品情報](https://bit-trade-one.co.jp/product/module/adir01p/)

本プロジェクトは有志による非公式の実装です。メーカーのGUIアプリケーション、そのソース、DLL、ファームウェアは同梱していません。

[メーカーの Windows 用 GUI ソース](https://github.com/bit-trade-one/ADIR01P-USB_IR_Remote_Controller_Advance/tree/9b9e5548b734d4236b9a2ab5bbcf994a4676c9bd/App_source) は別の配布物です。そちらの送信・受信アプリの `Form1.cs` には、Microchip の提供ソフトウェアを同社の PIC 製品に限って使う条件が記載されています。外部の配布物を利用する場合は、それぞれの許諾表示を確認してください。
