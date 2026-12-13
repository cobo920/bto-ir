# bto-ir の来歴と著作権表示

## USBプロトコルと赤外線のタイミング

ビット・トレード・ワンのUSB赤外線リモコンアドバンス用C#ライブラリ
`USB_IR_Remote_Controller_Advance_Library_v4.1.0.0` を、disklessfun 氏がCに移植し、
コマンドラインから使えるようにしたものが `bto_advanced_USBIR_cmd` です。
この由来は[ビット・トレード・ワンのサイトで配布されているC版 Ver.1.0.1](https://bit-trade-one.co.jp/wp/wp-content/uploads/mydownloads/bto_advanced_USBIR_cmd101.zip) の `README.txt` と `bto_advanced_USBIR_cmd.c` の冒頭に記載されています。

`bto-ir` は、このC版を参考にRustで実装しました。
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

## 関連資料

- [ビット・トレード・ワンの公開資料](https://bit-trade-one.co.jp/assemblydeskfiles/hobby/)
- [USB赤外線リモコンアドバンスの製品情報](https://bit-trade-one.co.jp/product/module/adir01p/)

本プロジェクトは有志による非公式の実装です。メーカーのGUIアプリケーション、そのソース、DLL、ファームウェアは同梱していません。リンク先の配布物には個別の利用条件があるため、各配布物の表示を確認してください。
