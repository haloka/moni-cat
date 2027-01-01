//! AI 解释的网络、钥匙圈和设置窗口。请求和回复的格式见 `moni_core::ai`。
//!
//! token 只存在系统钥匙圈里，读钥匙圈和连网都在后台线程做：系统可能会弹窗问要不要允许。

use std::ptr::NonNull;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{
    NSBackingStoreType, NSBorderType, NSButton, NSColor, NSFont, NSPanel, NSPopUpButton,
    NSScrollView, NSSecureTextField, NSStatusWindowLevel, NSTextField, NSTextView, NSView,
    NSWindowCollectionBehavior, NSWindowStyleMask, NSWorkspace,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{
    NSData, NSError, NSHTTPURLResponse, NSMutableURLRequest, NSString, NSURL, NSURLResponse,
    NSURLSession, NSURLSessionConfiguration,
};
use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};

use moni_core::ai::{
    Link, Provider, Request, STYLES, Settings, Trouble, Turn, cited, reply, request,
};
use moni_core::text::{Lang, Text, text};

use super::Delegate;

/// 钥匙圈里的名字；账户是哪一家。
const SERVICE: &str = "MoniCat AI";
/// 系统的错误码：钥匙圈里没有这一项。
const NOT_FOUND: i32 = -25300;
const TIMEOUT: Duration = Duration::from_secs(60);

/// 一次提问。
pub struct Job {
    pub provider: Provider,
    pub model: String,
    pub system: String,
    pub turns: Vec<Turn>,
    /// 新贴上的 token：能用才存进钥匙圈。为空时用钥匙圈里的。
    pub new_key: Option<String>,
    /// 要不要让它上网搜。
    pub search: bool,
}

type Answer = (u64, Result<(String, Vec<Link>), Trouble>);

/// 在后台提问，答案在主循环里收。
pub struct Line {
    send: Sender<Answer>,
    receive: Receiver<Answer>,
    last: u64,
}

impl Default for Line {
    fn default() -> Self {
        let (send, receive) = channel();
        Self {
            send,
            receive,
            last: 0,
        }
    }
}

impl Line {
    /// 返回这次提问的编号。
    pub fn ask(&mut self, job: Job) -> u64 {
        self.last += 1;
        let (id, send) = (self.last, self.send.clone());
        std::thread::spawn(move || {
            // 程序正在退出时没人收，不要紧。
            let _ = send.send((id, autoreleasepool(|_| answer(&job))));
        });
        id
    }

    pub fn answered(&self) -> Option<Answer> {
        self.receive.try_recv().ok()
    }
}

fn answer(job: &Job) -> Result<(String, Vec<Link>), Trouble> {
    let account = job.provider.code();
    let key = match &job.new_key {
        Some(key) => key.clone(),
        None => match get_generic_password(SERVICE, account) {
            Ok(key) => String::from_utf8(key).map_err(|_| Trouble::NoKey)?,
            Err(e) if e.code() == NOT_FOUND => return Err(Trouble::NoKey),
            Err(e) => {
                eprintln!("{account}: {e}");
                return Err(Trouble::Locked);
            }
        },
    };
    let r = request(
        job.provider,
        &job.model,
        &key,
        &job.system,
        &job.turns,
        job.search,
    );
    let (status, body) = post(&r).ok_or(Trouble::Network)?;
    let got = if job.search {
        cited(job.provider, status, &body)?
    } else {
        (reply(job.provider, status, &body)?, Vec::new())
    };
    if let Some(key) = &job.new_key {
        keep(SERVICE, account, key).map_err(|e| Trouble::Other(e.to_string()))?;
    }
    Ok(got)
}

/// 存进钥匙圈。旧的那笔只准存它的那一版程序读和改，所以不改它，换成新的一笔。
fn keep(service: &str, account: &str, key: &str) -> security_framework::base::Result<()> {
    let _ = delete_generic_password(service, account);
    set_generic_password(service, account, key.as_bytes())
}

/// 从钥匙圈里删掉。本来就没有也算删好了。
pub fn forget(provider: Provider) {
    if let Err(err) = delete_generic_password(SERVICE, provider.code()) {
        eprintln!("{}: {err}", provider.code());
    }
}

/// 发出去并等到回复；连不上返回 `None`。不留缓存和 cookie。
fn post(r: &Request) -> Option<(u16, String)> {
    let (status, body) = send(&r.url, &r.headers, &r.body)?;
    Some((status, String::from_utf8_lossy(&body).into_owned()))
}

/// 照系统的代理和证书发一个 POST，内容是 JSON。要在后台线程叫。
pub fn send(url: &str, headers: &[(&str, String)], body: &str) -> Option<(u16, Vec<u8>)> {
    let url = NSURL::URLWithString(&NSString::from_str(url))?;
    let ask = NSMutableURLRequest::requestWithURL(&url);
    ask.setHTTPMethod(&NSString::from_str("POST"));
    ask.setTimeoutInterval(TIMEOUT.as_secs_f64());
    ask.setHTTPBody(Some(&NSData::with_bytes(body.as_bytes())));
    let json = ("Content-Type", "application/json".to_owned());
    for (name, value) in headers.iter().chain([&json]) {
        ask.setValue_forHTTPHeaderField(
            Some(&NSString::from_str(value)),
            &NSString::from_str(name),
        );
    }
    let (send, receive) = channel();
    let done = RcBlock::new(
        move |data: *mut NSData, response: *mut NSURLResponse, _: *mut NSError| {
            // SAFETY: 系统保证回调期间参数有效，出错时为空。
            let got = unsafe {
                NonNull::new(response)
                    .zip(NonNull::new(data))
                    .and_then(|(r, d)| {
                        let status = r.as_ref().downcast_ref::<NSHTTPURLResponse>()?.statusCode();
                        Some((u16::try_from(status).ok()?, d.as_ref().to_vec()))
                    })
            };
            let _ = send.send(got);
        },
    );
    let session = NSURLSession::sessionWithConfiguration(
        &NSURLSessionConfiguration::ephemeralSessionConfiguration(),
    );
    // SAFETY: 回调只用到能跨线程的东西。
    let task = unsafe { session.dataTaskWithRequest_completionHandler(&ask, &done) };
    task.resume();
    session.finishTasksAndInvalidate();
    // 系统自己会超时，这里多等一点兜底。
    receive.recv_timeout(TIMEOUT * 2).ok().flatten()
}

/// 用默认浏览器打开网页。
pub fn browse(url: &str) {
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

const WIDTH: f64 = 440.0;
const HEIGHT: f64 = 520.0;
const MARGIN: f64 = 20.0;

pub struct AiWindow {
    panel: Retained<NSPanel>,
    provider: Retained<NSPopUpButton>,
    model: Retained<NSPopUpButton>,
    steps: Retained<NSTextField>,
    page: Retained<NSButton>,
    key: Retained<NSSecureTextField>,
    test: Retained<NSButton>,
    status: Retained<NSTextField>,
    forget: Retained<NSButton>,
    privacy: Retained<NSTextField>,
    style_label: Retained<NSTextField>,
    style: Retained<NSPopUpButton>,
    prompt: Retained<NSScrollView>,
}

impl AiWindow {
    pub fn create(mtm: MainThreadMarker, delegate: &Delegate) -> Self {
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(WIDTH, HEIGHT)),
            NSWindowStyleMask::Titled
                | NSWindowStyleMask::Closable
                | NSWindowStyleMask::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            false,
        );
        // SAFETY: 窗口由 `Retained` 管着，关闭时不能再多释放一次。
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setHidesOnDeactivate(false);
        panel.setBecomesKeyOnlyIfNeeded(true);
        panel.setLevel(NSStatusWindowLevel + 1);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::IgnoresCycle
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        let view = NSView::new(mtm);
        let inner = WIDTH - MARGIN * 2.0;
        let small = NSFont::systemFontOfSize(11.0);
        let label = |rect: CGRect, quiet: bool| {
            let made = NSTextField::wrappingLabelWithString(&NSString::new(), mtm);
            made.setFrame(rect);
            if quiet {
                made.setFont(Some(&small));
                made.setTextColor(Some(&NSColor::secondaryLabelColor()));
            }
            view.addSubview(&made);
            made
        };
        let choice = |rect: CGRect, action: Sel| {
            let made = popup(mtm, delegate, rect, action);
            view.addSubview(&made);
            made
        };
        let button = |rect: CGRect, action: Sel| {
            let made = push(mtm, delegate, rect, action);
            view.addSubview(&made);
            made
        };
        let provider = choice(at(MARGIN, 474.0, 140.0, 26.0), sel!(aiProvider:));
        let model = choice(
            at(MARGIN + 150.0, 474.0, inner - 150.0, 26.0),
            sel!(aiModel:),
        );
        let steps = label(at(MARGIN, 404.0, inner, 58.0), false);
        let page = button(at(MARGIN - 4.0, 370.0, 170.0, 28.0), sel!(aiPage:));
        let key = NSSecureTextField::new(mtm);
        key.setFrame(at(MARGIN, 334.0, inner - 140.0, 24.0));
        view.addSubview(&key);
        let test = button(
            at(WIDTH - MARGIN - 130.0, 332.0, 134.0, 28.0),
            sel!(aiTest:),
        );
        let status = label(at(MARGIN, 292.0, inner - 140.0, 34.0), false);
        let forget = button(
            at(WIDTH - MARGIN - 130.0, 298.0, 134.0, 28.0),
            sel!(aiForget:),
        );
        let privacy = label(at(MARGIN, 232.0, inner, 50.0), true);
        let style_label = label(at(MARGIN, 196.0, 120.0, 20.0), false);
        let style = choice(
            at(MARGIN + 126.0, 194.0, inner - 126.0, 26.0),
            sel!(aiStyle:),
        );
        let prompt = scroller(mtm, at(MARGIN, 20.0, inner, 164.0));
        view.addSubview(&prompt);
        panel.setContentView(Some(&view));
        Self {
            panel,
            provider,
            model,
            steps,
            page,
            key,
            test,
            status,
            forget,
            privacy,
            style_label,
            style,
            prompt,
        }
    }

    pub fn is_open(&self) -> bool {
        self.panel.isVisible()
    }

    pub fn open(&self) {
        if !self.is_open() {
            self.panel.center();
            self.panel.orderFrontRegardless();
        }
    }

    /// 照现在的设置填好每一栏。`note` 是绑定状态那一行，空的就写绑没绑定。
    pub fn show(&self, s: &Settings, models: &str, note: &str) {
        let t = text();
        let set = |label: &NSTextField, s: &str| label.setStringValue(&NSString::from_str(s));
        self.panel.setTitle(&NSString::from_str(t.ai_settings));
        fill(
            &self.provider,
            Provider::ALL.map(|p| p.label().to_owned()),
            s.provider as usize,
        );
        let list = s.provider.models(models);
        let chosen = s.model(models);
        let index = list.iter().position(|m| Some(&m.id) == chosen.as_ref());
        fill(
            &self.model,
            list.iter().enumerate().map(|(i, m)| {
                let mark = if i == 0 { t.ai_default } else { "" };
                format!("{}{mark}", m.name)
            }),
            index.unwrap_or(0),
        );
        set(&self.steps, t.ai_steps);
        self.page.setTitle(&NSString::from_str(t.ai_open_page));
        self.test.setTitle(&NSString::from_str(t.ai_test));
        self.forget.setTitle(&NSString::from_str(t.ai_forget));
        self.forget.setHidden(!s.is_bound());
        let bound = if s.is_bound() {
            t.ai_bound
        } else {
            t.ai_unbound
        };
        set(&self.status, if note.is_empty() { bound } else { note });
        set(
            &self.privacy,
            match s.provider {
                Provider::Google => t.ai_privacy_google,
                Provider::OpenAi => t.ai_privacy_openai,
            },
        );
        set(&self.style_label, t.ai_style);
        fill(&self.style, styles(t), s.style);
        let own = s.style == STYLES;
        if let Some(view) = text_view(&self.prompt) {
            let shown = if own && s.custom.is_empty() {
                t.ai_custom_hint
            } else {
                s.prompt(t)
            };
            view.setString(&NSString::from_str(shown));
            view.setEditable(own);
            // 内置的只能看，颜色浅一点。
            let color = if own {
                NSColor::labelColor()
            } else {
                NSColor::secondaryLabelColor()
            };
            view.setTextColor(Some(&color));
        }
    }

    pub fn tell(&self, note: &str) {
        self.status.setStringValue(&NSString::from_str(note));
    }

    pub fn can_test(&self, on: bool) {
        self.test.setEnabled(on);
    }

    /// 贴上来的 token，前后的空白去掉。
    pub fn key(&self) -> String {
        self.key.stringValue().to_string().trim().to_owned()
    }

    pub fn clear_key(&self) {
        self.key.setStringValue(&NSString::new());
    }

    /// 选中的服务和模型。
    pub fn picked(&self) -> (usize, usize) {
        (chosen(&self.provider), chosen(&self.model))
    }

    pub fn style(&self) -> usize {
        chosen(&self.style)
    }

    /// 用户自己写的内容；没在编辑，或者还是那句提示时为空。
    pub fn take_edit(&self) -> Option<String> {
        let view = text_view(&self.prompt).filter(|v| v.isEditable())?;
        let written = view.string().to_string().trim().to_owned();
        let hint = Lang::ALL.iter().any(|l| l.text().ai_custom_hint == written);
        (!hint).then_some(written)
    }
}

/// 讲法的名字，最后一个是自己写的。
pub fn styles(t: &Text) -> Vec<String> {
    let names = t.ai_styles.iter().map(|s| s.0);
    names.chain([t.ai_custom]).map(str::to_owned).collect()
}

pub fn at(x: f64, y: f64, width: f64, height: f64) -> CGRect {
    CGRect::new(CGPoint::new(x, y), CGSize::new(width, height))
}

pub fn popup(
    mtm: MainThreadMarker,
    delegate: &Delegate,
    rect: CGRect,
    action: Sel,
) -> Retained<NSPopUpButton> {
    let made = NSPopUpButton::initWithFrame_pullsDown(NSPopUpButton::alloc(mtm), rect, false);
    // SAFETY: `Delegate` 实现了用到的方法，而且和程序活得一样久。
    unsafe {
        made.setTarget(Some(AsRef::<AnyObject>::as_ref(delegate)));
        made.setAction(Some(action));
    }
    made
}

pub fn push(
    mtm: MainThreadMarker,
    delegate: &Delegate,
    rect: CGRect,
    action: Sel,
) -> Retained<NSButton> {
    // SAFETY: 同上。
    let made = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::new(),
            Some(AsRef::<AnyObject>::as_ref(delegate)),
            Some(action),
            mtm,
        )
    };
    made.setFrame(rect);
    made
}

pub fn fill(list: &NSPopUpButton, names: impl IntoIterator<Item = String>, chosen: usize) {
    list.removeAllItems();
    for name in names {
        list.addItemWithTitle(&NSString::from_str(&name));
    }
    list.selectItemAtIndex(chosen as isize);
}

/// 选中的是第几个。
pub fn chosen(list: &NSPopUpButton) -> usize {
    usize::try_from(list.indexOfSelectedItem()).unwrap_or(0)
}

/// 能滚动的文字框。
pub fn scroller(mtm: MainThreadMarker, rect: CGRect) -> Retained<NSScrollView> {
    dress(NSTextView::scrollableTextView(mtm), rect)
}

/// 摆好位置，设成纯文字和统一的样子。
pub fn dress(made: Retained<NSScrollView>, rect: CGRect) -> Retained<NSScrollView> {
    made.setFrame(rect);
    made.setBorderType(NSBorderType::LineBorder);
    if let Some(view) = text_view(&made) {
        view.setRichText(false);
        view.setFont(Some(&NSFont::systemFontOfSize(13.0)));
        view.setTextContainerInset(CGSize::new(4.0, 6.0));
    }
    made
}

pub fn text_view(scroll: &NSScrollView) -> Option<Retained<NSTextView>> {
    scroll.documentView()?.downcast().ok()
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;

    /// 真的走一遍网络：地址、请求头和内容都送到，出错的状态码也读得到正文。
    #[test]
    fn a_request_arrives_whole_and_the_reply_comes_back() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let seen = std::thread::spawn(move || {
            let (mut socket, _) = server.accept().unwrap();
            let mut got = Vec::new();
            let mut buffer = [0; 4096];
            while !got.ends_with("问题".as_bytes()) {
                let n = socket.read(&mut buffer).unwrap();
                assert!(n > 0, "没收完就断了");
                got.extend_from_slice(&buffer[..n]);
            }
            let body = "额度";
            write!(
                socket,
                "HTTP/1.1 429 Too Many\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            String::from_utf8(got).unwrap()
        });
        let r = Request {
            url: format!("http://127.0.0.1:{port}/v1/x"),
            headers: vec![("x-goog-api-key", "KEY".to_owned())],
            body: "问题".to_owned(),
        };
        assert_eq!(post(&r), Some((429, "额度".to_owned())));
        let seen = seen.join().unwrap();
        assert!(seen.starts_with("POST /v1/x "));
        assert!(seen.to_lowercase().contains("x-goog-api-key: key"));
        // 没人听的端口。
        assert_eq!(post(&r), None);
    }

    /// 别的程序存的 token 换得掉，换完自己读得到，系统也不用问。用的是假的 token。
    #[test]
    #[ignore = "会碰真的钥匙圈"]
    fn a_key_saved_by_another_build_can_be_replaced() {
        let service = format!("MoniCat test {}", std::process::id());
        let made = std::process::Command::new("security")
            .args([
                "add-generic-password",
                "-a",
                "google",
                "-w",
                "old",
                "-T",
                "",
            ])
            .args(["-s", &service])
            .status()
            .unwrap();
        assert!(made.success());
        keep(&service, "google", "new").unwrap();
        let got = get_generic_password(&service, "google");
        delete_generic_password(&service, "google").unwrap();
        assert_eq!(got.unwrap(), b"new");
        let gone = get_generic_password(&service, "google").unwrap_err();
        assert_eq!(gone.code(), NOT_FOUND);
    }

    /// 连真的服务，确认假的 token 会被认出来：`cargo test -- --ignored`。
    #[test]
    #[ignore = "需要网络"]
    fn both_services_reject_a_made_up_key() {
        for provider in Provider::ALL {
            let job = Job {
                provider,
                model: provider.models(moni_core::ai::MODELS)[0].id.clone(),
                system: "Reply OK.".to_owned(),
                turns: vec![Turn {
                    who: moni_core::ai::Who::User,
                    text: "OK?".to_owned(),
                }],
                new_key: Some("made-up-key".to_owned()),
                search: false,
            };
            assert_eq!(answer(&job), Err(Trouble::BadKey), "{}", provider.label());
        }
    }
}
