//! `lienzo.abrir` under `umbrix run`: shows the program in a browser window, where it can
//! draw, and ends when that window is closed.

use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;
use umbrix_ast::visit::prune_unused_acts;
use umbrix_eval::modules::Project;
use umbrix_eval::server::{self, Handler, Options, Request, Response};
use umbrix_eval::websocket::Socket;
use umbrix_eval::{permissions, stdlib, Canvas, Value};

/// Tells this program whether the page is still open.
const PRESENCE: &str = "<script>new WebSocket(`ws://${location.host}/`);</script>";
/// Time for a page to come back after being reloaded.
const RELOAD: Duration = Duration::from_secs(2);

pub fn show(canvas: Canvas) -> Result<(), String> {
    let project = Project::load(canvas.name, canvas.code, canvas.base_dir)
        .map_err(|e| e.errors.iter().map(|d| e.sources.format(d)).collect::<String>())?;
    let title = Path::new(canvas.name).file_stem().unwrap_or_default();
    let page = umbrix_web::build_page(&prune_unused_acts(&project.flatten()), &title.to_string_lossy());
    let (body, end) = page.html.rsplit_once("</body>").unwrap_or((&page.html, ""));
    let html = format!("{body}{PRESENCE}</body>{end}");

    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let url = format!("http://{}", listener.local_addr().map_err(|e| e.to_string())?);
    println!("El programa dibuja en {url}");
    let size = [canvas.width + 60, canvas.height + 100].map(Value::Int);
    let args = [&[Value::text(url)][..], &size].concat();
    if !matches!(stdlib::call_stdlib("os.launch_window", &args, Default::default()), Some(Ok(_))) {
        println!("Abre esa dirección en tu navegador. Para terminar cierra la página, o pulsa Ctrl+C.");
    }

    let (closed, ended) = mpsc::channel();
    let base_dir = canvas.base_dir.to_path_buf();
    // The server never returns: it ends with the program.
    thread::spawn(move || {
        let mut site = Site {
            html,
            base_dir,
            pages: 0,
            changes: closed,
        };
        let options = Options {
            local_only: true,
            ..Options::default()
        };
        server::start(listener, options, false).inbox.attend(&mut site)
    });
    // Nobody has come yet: there is no hurry.
    let mut pages = ended.recv().map_err(|e| e.to_string())?;
    loop {
        pages = if pages > 0 {
            ended.recv().map_err(|e| e.to_string())?
        } else {
            match ended.recv_timeout(RELOAD) {
                Ok(pages) => pages,
                Err(_) => return Ok(()),
            }
        };
    }
}

struct Site {
    html: String,
    base_dir: PathBuf,
    /// Pages that are open now.
    pages: usize,
    changes: mpsc::Sender<usize>,
}

impl Site {
    fn page(&mut self, pages: usize) {
        self.pages = pages;
        let _ = self.changes.send(pages);
    }
}

impl Handler for Site {
    fn request(&mut self, req: Request) -> Response {
        if req.target == "/" {
            let mut res = Response::text(200, self.html.clone());
            res.headers = vec![("Content-Type".into(), "text/html; charset=utf-8".into())];
            // The program runs in the browser now: there it only reaches the same sites.
            if let Some(hosts) = permissions::page_hosts() {
                // `local_only` made sure that it is a name of this computer.
                let own = req.header("host").unwrap_or_default();
                let policy = format!(
                    "default-src 'self' 'unsafe-inline' data: blob:; connect-src 'self' ws://{own} {hosts}; form-action 'none'; base-uri 'none'"
                );
                res.headers.push(("Content-Security-Policy".into(), policy));
            }
            return res;
        }
        picture(&self.base_dir, &req.target).unwrap_or_else(|| Response::text(404, "404"))
    }

    fn open(&mut self, _: Request, _: &Socket) -> Option<Response> {
        self.page(self.pages + 1);
        None
    }

    fn closed(&mut self, _: i64) {
        self.page(self.pages - 1);
    }
}

/// The pictures next to the program, and nothing else from its folder.
fn picture(base_dir: &Path, target: &str) -> Option<Response> {
    let path = server::percent_decode(target.split('?').next()?.trim_start_matches('/'));
    let safe = !path.contains(['\\', ':']) && path.split('/').all(|p| !p.starts_with('.') && !p.is_empty());
    if !safe {
        return None;
    }
    let kind = match path.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        _ => return None,
    };
    let file = base_dir.join(&path);
    let _turn = permissions::files_turn();
    if !permissions::may_read(&file) {
        return None;
    }
    let body = fs::read(file).ok()?;
    Some(Response {
        status: 200,
        headers: vec![("Content-Type".into(), kind.into())],
        body,
    })
}
