//! 陪练：不开窗口，往房间里放几只由电脑带着的动物，一个人也能试玩。只连本机的 imehub。
//!
//! `cargo run -p moni-net --example bots -- <http://127.0.0.1:端口> <公钥> <房间码> <几只> <几秒>`

use std::sync::Arc;
use std::time::{Duration, Instant};

use moni_core::zoo::bot::Bot;
use moni_core::zoo::game::{Game, Out};
use moni_net::Keys;
use moni_net::hub::{Hub, HubKeys, Local};
use moni_net::session::{News, Session, Ticket};

const NAMES: [&str; 8] = [
    "小林", "老王", "Yuki", "阿杰", "小美", "佐藤", "Lily", "大熊",
];

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [url, key, code, n, secs] = args.as_slice() else {
        return Err("参数：地址 公钥 房间码 几只 几秒".to_owned());
    };
    let keys = HubKeys::parse([key.as_str()]).ok_or("公钥的格式不对")?;
    let n: usize = n.parse().map_err(|_| "几只要写数字")?;
    let secs: u64 = secs.parse().map_err(|_| "几秒要写数字")?;
    let mut pets = Vec::new();
    for i in 0..n {
        let hub = Arc::new(Hub::new(Box::new(Local), url, keys.clone()));
        let pet = Arc::new(Keys::new(None)?);
        let (name, skin) = (NAMES[i % NAMES.len()], (i % 4) as u8);
        let got = hub
            .join(&pet, code, name, skin, &[])
            .map_err(|why| format!("加入不了: {why:?}"))?;
        let ticket = Ticket {
            room: got.room,
            no: got.no,
            token: got.token,
        };
        let dir = std::env::temp_dir().join(format!("moni-zoo-bot-{}-{i}", std::process::id()));
        let at = (200.0 * i as f64 + 150.0, 300.0);
        let game = Game::new(got.no, skin, got.roster.rules, at);
        let session = Session::open(hub, pet, ticket, skin, dir.clone(), true)?;
        pets.push((session, game, Bot::new(got.no * 7 + 1), dir));
    }
    println!("{n} 只陪练进了房间，玩 {secs} 秒");
    let (start, mut last) = (Instant::now(), Instant::now());
    while start.elapsed() < Duration::from_secs(secs) {
        std::thread::sleep(Duration::from_millis(15));
        let dt = last.elapsed().as_secs_f64();
        last = Instant::now();
        for (session, game, bot, _) in &mut pets {
            for n in session.news() {
                match n {
                    News::Roster(r) => game.set_rules(r.rev, r.rules),
                    News::State(no, s) => game.state_from(no, s),
                    News::Event(no, e) => game.event_from(no, e),
                    News::Slip(id, slip, signed) => {
                        let no = slip.no;
                        if game.slip(id, slip) {
                            session.keep(id, no, &signed);
                        }
                    }
                    News::Linked(no) => {
                        game.meet(no);
                        if let Some(e) = game.current() {
                            session.tell(no, e);
                        }
                    }
                    News::Lost(no) => game.leave(no),
                    News::Out(why) => return Err(format!("出了房间: {why:?}")),
                    News::Failed(err) => return Err(err),
                    News::Hub(_) | News::Board(_) => {}
                }
            }
            let (input, mut out) = (bot.play(game), Vec::new());
            game.step(dt, &input, &mut out);
            game.seen.clear();
            for o in out {
                match o {
                    Out::State(s) => session.state(s),
                    Out::Event(e) => session.event(e),
                    Out::Slip(start, slip) => session.slip(&start, &slip),
                    Out::Done(..) => {}
                }
            }
        }
    }
    for (session, .., dir) in pets {
        session.leave(false);
        let _ = std::fs::remove_dir_all(dir);
    }
    std::thread::sleep(Duration::from_secs(1));
    Ok(())
}
