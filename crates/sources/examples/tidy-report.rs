use diffwire_core::{Catalog, TidySectionKind};
use diffwire_sources::RefreshService;
use diffwire_storage::Database;
use pulldown_cmark::{Options, Parser, html};
use std::{
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
};

#[allow(clippy::disallowed_methods, reason = "a report for developers")]
fn render(md: &str) -> String {
    let mut buf = String::new();
    html::push_html(
        &mut buf,
        Parser::new_ext(md, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH),
    );
    ammonia::clean(&buf)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    diffwire_sources::run_if_worker();
    let mut args = std::env::args().skip(1);
    let path = args.next().ok_or("missing database copy")?;
    let out = PathBuf::from(args.next().ok_or("missing output directory")?);
    fs::create_dir_all(&out)?;
    let now = jiff::Timestamp::now();
    let db = Arc::new(Mutex::new(Database::open(&path, now)?));
    let mut ids = args.collect::<Vec<_>>();
    let mut flag = |name: &str| {
        let count = ids.len();
        ids.retain(|arg| arg != name);
        ids.len() != count
    };
    let refresh = flag("--refresh");
    let add_library = flag("--add-library");
    if add_library {
        let mut db = db.lock().map_err(|_| "database lock poisoned")?;
        let have = db
            .catalog()?
            .sources
            .into_iter()
            .map(|s| s.id)
            .collect::<Vec<_>>();
        let missing = Catalog::bundled()?
            .sources
            .into_iter()
            .map(|s| s.id)
            .filter(|id| !have.contains(id))
            .collect::<Vec<_>>();
        db.add_library_sources(&missing, &[], false)?;
    }
    let rt = tokio::runtime::Runtime::new()?;
    let service = RefreshService::new(db.clone(), |event| {
        if let diffwire_sources::Event::Checked {
            source_id,
            status,
            error,
            ..
        } = event
        {
            eprintln!("{source_id}: {} {error:?}", status.as_str())
        }
    })?;
    if refresh {
        let targets = if ids.is_empty() {
            db.lock()
                .map_err(|_| "database lock poisoned")?
                .catalog()?
                .sources
                .into_iter()
                .map(|s| s.id)
                .collect()
        } else {
            ids.clone()
        };
        for id in &targets {
            rt.block_on(service.refresh_source(id, true, now))?;
        }
    }
    let conn = rusqlite::Connection::open(path)?;
    let mut rows = conn.prepare(
        "SELECT id FROM releases WHERE source_id=? ORDER BY published_at DESC,release_key DESC",
    )?;
    let db = db.lock().map_err(|_| "database lock poisoned")?;
    let esc = ammonia::clean_text;
    let mut summary = Vec::new();
    for source in db.catalog()?.sources {
        let id = source.id;
        if !ids.is_empty() && !ids.contains(&id) {
            continue;
        }
        let mut page = String::from(
            "<!doctype html><meta charset=utf-8><style>body{background:#19191c;color:#ddd;font:15px/1.55 system-ui;margin:2rem}article{display:grid;grid-template-columns:1fr 1fr;gap:2rem}section{min-width:0;overflow-wrap:anywhere}pre{white-space:pre-wrap}a{color:#aacaff}b{background:#383840;padding:2px 5px}img{max-width:100%}h2{border-top:1px solid #555}</style>",
        );
        let (mut notes, mut other) = (0, Vec::new());
        for key in rows.query_map([&id], |r| r.get::<_, String>(0))? {
            notes += 1;
            let r = db.get_release(&key?)?.release;
            let t = rt.block_on(service.tidy(&r, Some(source.name.clone())));
            page += &format!(
                "<h2>{} · {} · {} · time known {}</h2><article><section><small>Original</small><h3>{}</h3>{}</section><section><small>Tidy</small><h3>{}</h3>",
                esc(&source.name),
                esc(r.version.as_deref().unwrap_or_default()),
                r.published_at,
                r.published_time_known,
                esc(&r.title),
                render(&r.body_markdown),
                esc(&t.title)
            );
            if let Some(n) = t.partial_changes {
                page += &format!(
                    "Partial notes · {n} changes available <a href='{}'>Source</a>",
                    esc(&r.url)
                );
            }
            for s in t.sections {
                if s.kind == TidySectionKind::OtherChanges {
                    other.extend(s.items.iter().map(|item| {
                        format!(
                            "{} {}: {}",
                            r.version.as_deref().unwrap_or_default(),
                            r.published_at,
                            item.markdown
                        )
                    }));
                }
                page += &format!("<h4>{}</h4>", esc(&s.title));
                if let Some(md) = s.prose_markdown {
                    page += &render(&md)
                }
                for (i, item) in s.items.iter().enumerate() {
                    for tag in &item.tags {
                        page += &format!("<b>{}</b> ", esc(tag))
                    }
                    page += &render(&format!("- {}", item.markdown));
                    for (_, md) in s.prose_after.iter().filter(|(n, _)| *n as usize == i + 1) {
                        page += &render(md)
                    }
                }
            }
            if let Some(md) = t.footer_markdown {
                page += &render(&md)
            }
            if let Some(md) = t.credits_markdown {
                page += "<h4>Contributors</h4>";
                page += &render(&md)
            }
            page += "</section></article>";
        }
        let file = format!("{}.html", id.replace(['/', '\\'], "_"));
        fs::write(out.join(&file), page)?;
        summary.push(serde_json::json!({
            "id": id, "name": source.name, "report": file, "notes": notes, "other_changes": other,
        }));
    }
    fs::write(
        out.join("summary.json"),
        serde_json::to_string_pretty(&summary)?,
    )?;
    Ok(())
}
