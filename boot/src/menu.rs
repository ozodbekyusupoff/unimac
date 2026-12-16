//! Full-screen menu. Arrows and Enter, or the number of an item.
use alloc::{format, string::String, vec::Vec};
use core::{fmt::Write, time::Duration};
use uefi::{boot, proto::console::text::{Color, Key, Output, ScanCode}, system};

/// Esc selects `None`. With `seconds`, the first item is chosen when nobody presses a key.
pub fn choose(title: &str, text: &[String], items: &[String], mut current: usize, seconds: Option<u32>) -> Option<usize> {
    drain();
    draw(title, text, items, current);
    let mut left = seconds.map(|s| s * 20);
    loop {
        if let Some(n) = left.as_mut() {
            if n.is_multiple_of(20) {
                status(&format!("{} starts in {} s. Press any key to stop.", items[current], *n / 20));
            }
            if *n == 0 {
                return Some(current);
            }
            *n -= 1;
        }
        let Some(key) = read_key() else {
            boot::stall(Duration::from_millis(50));
            continue;
        };
        if left.take().is_some() {
            status(HELP);
        }
        match key {
            Key::Special(ScanCode::UP) => current = current.checked_sub(1).unwrap_or(items.len() - 1),
            Key::Special(ScanCode::DOWN) => current = (current + 1) % items.len(),
            Key::Special(ScanCode::ESCAPE) => return None,
            Key::Printable(c) => match char::from(c) {
                '\r' | '\n' => return Some(current),
                c => match c.to_digit(10) {
                    Some(n) if (1..=items.len()).contains(&(n as usize)) => return Some(n as usize - 1),
                    _ => continue,
                },
            },
            _ => continue,
        }
        draw(title, text, items, current);
    }
}

const HELP: &str = "Up/Down or a number: choose    Enter: open    Esc: back";

/// Shows long text page by page.
pub fn show(title: &str, text: &[String]) {
    let (columns, rows) = size();
    let lines: Vec<String> = text.iter().flat_map(|l| wrap(l, columns - 6)).collect();
    let pages = lines.chunks(rows.saturating_sub(8).max(1));
    let (count, next) = (pages.len(), [String::from("Continue")]);
    for (i, page) in pages.enumerate() {
        if choose(&format!("{title} ({}/{count})", i + 1), page, &next, 0, None).is_none() {
            return;
        }
    }
}

/// Plain black screen for the log of a running job.
pub fn clear() {
    let _ = system::with_stdout(|o| {
        o.set_color(Color::LightGray, Color::Black)?;
        o.clear()
    });
}

pub fn read_key() -> Option<Key> {
    system::with_stdin(|i| i.read_key()).ok().flatten()
}

/// Keys pressed while a job was running must not choose anything.
fn drain() {
    while read_key().is_some() {}
}

fn size() -> (usize, usize) {
    system::with_stdout(|o| o.current_mode()).ok().flatten().map_or((80, 25), |m| (m.columns().max(40), m.rows().max(12)))
}

fn wrap(line: &str, width: usize) -> Vec<String> {
    let mut out = alloc::vec![String::new()];
    for word in line.split(' ') {
        let last = out.last_mut().unwrap();
        if !last.is_empty() && last.chars().count() + 1 + word.chars().count() > width {
            out.push(word.into());
        } else {
            if !last.is_empty() {
                last.push(' ');
            }
            last.push_str(word);
        }
    }
    out
}

/// One line, cut or padded to `width`; firmware fonts are only sure to have ASCII.
fn fit(s: &str, width: usize) -> String {
    let s: String = s.chars().map(|c| if c.is_ascii_graphic() || c == ' ' { c } else { '?' }).take(width).collect();
    format!("{s:width$}")
}

fn put(o: &mut Output, row: usize, s: &str, fg: Color, bg: Color, width: usize) {
    let _ = o.set_cursor_position(3, row);
    let _ = o.set_color(fg, bg);
    let _ = o.write_str(&fit(s, width));
}

fn draw(title: &str, text: &[String], items: &[String], current: usize) {
    let (columns, rows) = size();
    let width = columns - 6;
    let text: Vec<String> = text.iter().flat_map(|l| wrap(l, width)).collect();
    system::with_stdout(|o| {
        let _ = o.enable_cursor(false);
        let _ = o.set_color(Color::White, Color::Blue);
        let _ = o.clear();
        put(o, 1, title, Color::Yellow, Color::Blue, width);
        for (i, l) in text.iter().take(rows.saturating_sub(items.len() + 6)).enumerate() {
            put(o, 3 + i, l, Color::White, Color::Blue, width);
        }
        for (i, item) in items.iter().enumerate() {
            let row = rows - 3 - items.len() + i;
            let (fg, bg) = if i == current { (Color::Black, Color::LightGray) } else { (Color::White, Color::Blue) };
            put(o, row, &format!(" {}. {item}", i + 1), fg, bg, width);
        }
    });
    status(HELP);
}

fn status(s: &str) {
    let (columns, rows) = size();
    system::with_stdout(|o| put(o, rows - 2, s, Color::LightCyan, Color::Blue, columns - 6));
}
