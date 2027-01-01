# 动物园：玩法和做法

几台电脑上的墨霓进同一个房间，互相看得见，还能打架。可以玩的样机和完整设计稿：<https://claude.ai/artifact/AfURaSXZnAaAo8c7gjWKNa>（只有作者能看）。

## 玩法

- **和平 / 应战**：默认和平，别人的动物缩在屏幕底部，打不着也碰不疼。点了应战才铺满屏幕，双方都应战才能互相伤害。
- **三招**：带着猫冲过去撞人（5～12）；单击发射键发弹幕（20 蓝，5 颗，每颗 3）；按住 1 秒放大招（80 蓝，24 颗，每颗 3，一个人最多中 5 颗）。
- **血和蓝**：各 100。6 秒没挨打每秒回 5 血，蓝每秒回 8，撞中别人再回 10。血没了晕 5 秒，回来时 60 血、至少 50 蓝，3 秒打不到。8 秒没动就休战，也打不到。
- **对局**：谁都能开，倒数 10 秒，打三分钟，按撂倒次数排名，发六块奖牌。两局之间随便打，不算战绩。
- **级别**：30 级，只换称号和外观，不加战斗力。经验的算法在 buildplay 仓库的 `docs/zoo-protocol.md`。
- 房间参数由建房间的人定，从下一局生效。

## 怎么连

- 建房间、房间码、成员名单和战绩在 imehub（接口见 buildplay 仓库的 `docs/zoo-protocol.md`）。
- 拿到名单以后，电脑之间用 [mini-sdr](https://github.com/haloka/mini-sdr) 直连，认证和加密都在那里。名单外的连不进来，被踢的马上断开。借用它的远程控制类型，所以连上以后先对一次暗号（`moni-net` 的 `HELLO`），不是动物园就断开。
- 没有局域网广播，也没有云端中继：两个网段不能互访就连不上，房间窗口里会写明。
- 每台电脑只管自己的动物。位置每秒最多 30 次，丢了不补；发射、挨打、倒下走可靠通道。挨打的人说了算。

## Mac 上不一样的地方

- 发射键默认是 Control+Option，也可以改成右边的 Option：笔记本没有右边的 Control。不读按了哪个键，只向系统问一共敲了几下。
- 第一次进房间时，系统会问要不要允许连接本地网络里的设备，要允许才连得上别人。
- 宠物的钥匙和房间凭证存在 `~/Library/Application Support/MoniCat/zoo/pet.json`，只有自己的账户读得到。不放钥匙圈，因为程序每换一版系统都会再问一次登录密码。
- 别的程序全屏时照样显示，和平时的猫一样。

## 代码

| 位置 | 内容 |
|---|---|
| `moni-core/src/zoo/rules.rs` | 场地、招式、数值 |
| `moni-core/src/zoo/game.rs` | 一台电脑上的对局 |
| `moni-core/src/zoo/wire.rs` | 电脑之间传什么 |
| `moni-core/src/zoo/level.rs` | 名次、经验、级别，和服务端用同一份标准答案 `results.json` |
| `moni-core/src/zoo/show.rs`、`paint.rs`、`view.rs` | 画面 |
| `moni-core/src/zoo/battle.rs` | 在内存里把几台“电脑”连起来打的测试 |
| `moni-net` | 加入房间、直连、交战绩 |
| `moni-cat/src/zoo.rs`、`arena.rs`、`zoo_window.rs` | Windows 上的窗口、按键和菜单 |
| `moni-cat-mac/src/mac/zoo.rs`、`arena.rs`、`room.rs` | Mac 上的，和 Windows 的一一对应，改的时候两边一起改 |

`engine.js` 是样机的规则，数值从这里来。`results-golden.js` 生成 `results.json`，改了经验的算法就重新生成，两个仓库一起换。

## 一个人怎么试

buildplay 仓库放在旁边，装好 Go、Rust 和 PostgreSQL（带 pgvector），在 PowerShell 里：

```powershell
pwsh -ExecutionPolicy Bypass -File docs\zoo\try.ps1          # 起临时的数据库、服务端、一只猫和三只陪练
pwsh -ExecutionPolicy Bypass -File docs\zoo\try.ps1 -Stop    # 全部停掉、清掉
```

也可以自己在一台电脑上开几份，都连本机的 imehub。下面这些开关平时用不到：

| 开关 | 作用 |
|---|---|
| `--zoo-profile 名字` | 多开：钥匙、设置和数据各用各的 |
| `--zoo-hub 地址 --zoo-key 公钥` | 连本机的 imehub，只收 `http://127.0.0.1:端口`；电脑之间也只走本机 |
| `--zoo-code 房间码 --zoo-name 名字` | 一打开就按这个码加入，哪怕还记着上次的房间 |
| `--zoo-auto` | 自己的猫由电脑带着打 |
| `--zoo-fight` | 一打开就应战，由人操作 |
| `--zoo-quiet` | 不显示任何窗口，只在后台陪着测；一台电脑上同时显示几份会有重影 |
| `--zoo-start` | 有人应战就自动开局 |
| `--zoo-log 文件` | 每秒把对局记一行，几份可以对着看 |
| `--zoo-visible` | 投屏和截图里也看得到 |

陪练（不开窗口）：`cargo run --release -p moni-net --example bots -- http://127.0.0.1:18223 <公钥> <房间码> 7 120`。

改了画面，用 `ZOO_PICTURE=<文件夹> cargo test -p moni-cat picture -- --ignored` 离屏画几张来看。

## 不做的

- 界面上没有「退出房间」，也不能删自己的战绩（2027-01-01 定的，先不做）。要离开，由开房间的人移出，或者关掉房间。
- 不装键盘钩子，不读按了哪个键。只有按住发射键时，看一眼有没有别的键也按着：有就当作快捷键，不发射。
- 不告诉别人你在打字。打字时猫停着，别人看到的和你没动鼠标一样。
- 投屏和截图里默认看不到动物园。Mac 上只是请系统略过，新版 macOS 的有些截屏方式不理会，投屏前先切回和平或退出更稳妥。
