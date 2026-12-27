//! The internet of the play: a small web server on this computer with a mailbox, news with pictures and moving ads, a big
//! table, long articles, a film (made by the browser itself) and downloads at the speed of a home connection.
use super::sys::sleep;
use crate::rng::Rng;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};

pub const PORT: u16 = 8733;

const STYLE: &str = "<!doctype html><meta charset=utf-8><style>body{font:16px sans-serif;margin:24px;max-width:1000px}td{border:1px solid #ccc;padding:3px 8px}img{margin:6px}.ad{height:90px;background:linear-gradient(90deg,#f80,#08f);animation:m 3s infinite alternate}@keyframes m{to{transform:translateX(200px)}}input{width:60%;font-size:18px}</style>";
const WORDS: &str = "The quick brown fox jumps over the lazy dog and then goes home for dinner, because it is late and the day was long. ";

fn page(kind: &str, n: u64) -> String {
    let mut r = Rng::new(n, kind);
    let body = match kind {
        "mail" => format!(
            "<title>Inbox {n}</title><h1>Inbox</h1><input placeholder='Search or write'><table id=t>{}</table><script>let k=0;setInterval(()=>{{const x=t.insertRow(0);x.insertCell().textContent='New message '+(++k);x.insertCell().textContent=new Date().toLocaleTimeString()}},4000)</script>",
            (0..1500).map(|i| format!("<tr><td>Person {}<td>About the thing number {i}<td>{}:{:02}", r.range(1, 90), i % 24, i % 60)).collect::<String>()
        ),
        "news" => format!(
            "<title>News {n}</title><h1>News of today</h1><div class=ad></div>{}<div class=ad></div><canvas id=c width=600 height=80></canvas><script>const g=c.getContext('2d');let i=0;setInterval(()=>{{i++;for(let y=0;y<80;y+=8)for(let x=0;x<600;x+=8){{g.fillStyle=`hsl(${{(x+y+i*5)%360}} 80% 60%)`;g.fillRect(x,y,8,8)}}}},60)</script>",
            (0..40).map(|i| format!("<h2>Story {i}</h2><img src=/img/{}.bmp width=320><p>{}", r.range(1, 400), WORDS.repeat(6))).collect::<String>()
        ),
        "sheet" => format!(
            "<title>Household budget {n}</title><h1>Budget</h1><input placeholder='Comment'><table>{}</table><script>const d=[...document.querySelectorAll('td')];setInterval(()=>{{let s=0;for(const x of d)s+=+x.textContent;d[0].textContent=s%1000}},5000)</script>",
            (0..400).map(|_| format!("<tr>{}", (0..14).map(|_| format!("<td contenteditable>{}", r.range(1, 9999))).collect::<String>())).collect::<String>()
        ),
        "film" => FILM.into(),
        "call" => CALL.into(),
        "slides" => format!("<title>Presentation</title><style>section{{height:100vh;font-size:60px}}</style>{}", (1..30).map(|i| format!("<section>Slide {i}<br><img src=/img/{i}.bmp width=500></section>")).collect::<String>()),
        _ => format!("<title>Article {n}</title><h1>A long article</h1><input placeholder='Write a comment'>{}", (0..300).map(|i| format!("<p>{i}. {}", WORDS.repeat(1 + (i % 4) as usize))).collect::<String>()),
    };
    format!("{STYLE}{body}")
}

/// Draws a moving picture, records it for 12 s with the browser's own encoder, then plays it for ever.
const FILM: &str = "<title>Film</title><video id=v width=960 height=540 autoplay loop muted></video><script>
const c=document.createElement('canvas');c.width=1280;c.height=720;const g=c.getContext('2d');let i=0;
const t=setInterval(()=>{i++;for(let k=0;k<60;k++){g.fillStyle=`hsl(${(i*3+k*40)%360} 80% 50%)`;g.fillRect((k*97+i*7)%1280,(k*53+i*3)%720,120,90)}},33);
const s=c.captureStream(30),r=new MediaRecorder(s,{mimeType:'video/webm',videoBitsPerSecond:6e6}),b=[];r.ondataavailable=e=>b.push(e.data);
r.onstop=()=>{clearInterval(t);v.srcObject=null;v.src=URL.createObjectURL(new Blob(b,{type:'video/webm'}));v.play()};v.srcObject=s;v.play();r.start();setTimeout(()=>r.stop(),12000)</script>";

/// A video call with three others, over the browser's real call machinery, with both ends on this page.
const CALL: &str = "<title>Call</title><p>Meeting</p><script>
const c=document.createElement('canvas');c.width=1280;c.height=720;const g=c.getContext('2d');let i=0;
setInterval(()=>{i++;for(let k=0;k<40;k++){g.fillStyle=`hsl(${(i+k*40)%360} 60% 50%)`;g.fillRect((k*97+i*5)%1280,(k*53+i*2)%720,160,120)}},33);
const s=c.captureStream(30);for(let n=0;n<3;n++)(async()=>{const a=new RTCPeerConnection,b=new RTCPeerConnection;
a.onicecandidate=e=>e.candidate&&b.addIceCandidate(e.candidate);b.onicecandidate=e=>e.candidate&&a.addIceCandidate(e.candidate);
const v=document.createElement('video');v.width=420;v.autoplay=true;v.muted=true;document.body.append(v);b.ontrack=e=>v.srcObject=e.streams[0];
s.getTracks().forEach(t=>a.addTrack(t,s));await a.setLocalDescription(await a.createOffer());await b.setRemoteDescription(a.localDescription);
await b.setLocalDescription(await b.createAnswer());await a.setRemoteDescription(b.localDescription)})()</script>";

fn picture(n: u64) -> Vec<u8> {
    let (w, h) = (640u32, 400u32);
    let mut b = b"BM".to_vec();
    for v in [w * h * 3 + 54, 0, 54, 40, w, h, 1 | 24 << 16, 0, w * h * 3, 2835, 2835, 0, 0] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend((0..w * h * 3).map(|i| ((i / (w * 3) * n as u32 / 7) ^ (i % (w * 3) / 5)) as u8));
    b
}

fn answer(mut c: TcpStream) -> std::io::Result<()> {
    let mut lines = BufReader::new(c.try_clone()?).lines();
    while let Some(Ok(l)) = lines.next() {
        let path = l.split(' ').nth(1).unwrap_or("/").to_string();
        while let Some(Ok(h)) = lines.next() {
            if h.is_empty() {
                break;
            }
        }
        let part: Vec<&str> = path.trim_matches('/').split(['/', '.']).collect();
        let n = part.get(1).and_then(|x| x.parse::<u64>().ok()).unwrap_or(1);
        match part[0] {
            // /dl/300/40/name: 300 MB at 40 MB a second
            "dl" => {
                let speed = part.get(2).and_then(|x| x.parse::<u64>().ok()).unwrap_or(40).max(1);
                let name = part.get(3).copied().unwrap_or("film");
                write!(c, "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"{name}.bin\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", n << 20)?;
                let mut r = Rng::new(n, name);
                let mut b = vec![0u8; 1 << 20];
                for _ in 0..n {
                    b.chunks_exact_mut(8).for_each(|x| x.copy_from_slice(&r.next().to_le_bytes()));
                    c.write_all(&b)?;
                    sleep((1000 / speed) as u32);
                }
                return Ok(());
            }
            "img" => {
                let b = picture(n);
                write!(c, "HTTP/1.1 200 OK\r\nContent-Type: image/bmp\r\nContent-Length: {}\r\n\r\n", b.len())?;
                c.write_all(&b)?;
            }
            kind => {
                let b = page(kind, n);
                write!(c, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{b}", b.len())?;
            }
        }
    }
    Ok(())
}

pub fn run() {
    let Ok(l) = TcpListener::bind(("127.0.0.1", PORT)) else { return println!("::error::the port of the web server is taken") };
    for c in l.incoming().flatten() {
        std::thread::spawn(move || answer(c));
    }
}
