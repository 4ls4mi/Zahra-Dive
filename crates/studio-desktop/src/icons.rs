//! Detailed coloured icons: small SVG drawings (a gradient body with light details) for the
//! Segoe glyphs the Studio uses. Each icon has its own colour; buttons light up in it when
//! hovered and pressed. Glyphs without a drawing keep the font glyph, tinted in their colour.

use eframe::egui::{self, Color32};
use std::collections::HashMap;
use std::sync::Mutex;

/// (glyph, main colour, body). In a body `G` is the gradient fill, `D` the dark shade of the
/// colour, `W` the light detail colour.
const SET: &[(&str, u32, &str)] = &[
    // add
    ("\u{E710}", 0x4ADE80, r##"<circle cx="12" cy="12" r="10" fill="G"/><path d="M12 7v10M7 12h10" stroke="W" stroke-width="2.4" stroke-linecap="round"/>"##),
    // send
    ("\u{E724}", 0x60A5FA, r##"<path d="M2.5 11.2 20.6 3.4c.8-.3 1.5.4 1.2 1.2l-7.8 18.1c-.4.8-1.5.7-1.7-.1l-1.9-7-7-1.9c-.8-.2-.9-1.3-.1-1.7z" fill="G"/><path d="M10.4 13.6 21 4" stroke="W" stroke-width="1.6" stroke-linecap="round" opacity=".85"/>"##),
    // stop
    ("\u{E71A}", 0xF87171, r##"<rect x="4" y="4" width="16" height="16" rx="4" fill="G"/><rect x="6.5" y="6" width="11" height="3" rx="1.5" fill="W" opacity=".35"/>"##),
    // pause
    ("\u{E769}", 0xFBBF24, r##"<rect x="5" y="4" width="5" height="16" rx="2" fill="G"/><rect x="14" y="4" width="5" height="16" rx="2" fill="G"/><rect x="6" y="5" width="1.6" height="8" rx=".8" fill="W" opacity=".5"/><rect x="15" y="5" width="1.6" height="8" rx=".8" fill="W" opacity=".5"/>"##),
    // play
    ("\u{E768}", 0x34D399, r##"<path d="M7 4.2c0-1 1.1-1.6 1.9-1l11 7.8c.7.5.7 1.5 0 2l-11 7.8c-.8.6-1.9 0-1.9-1z" fill="G"/><path d="M9 7v5" stroke="W" stroke-width="1.6" stroke-linecap="round" opacity=".6"/>"##),
    // attach
    ("\u{E723}", 0x93C5FD, r##"<path d="M16.5 7.5 9 15a2.1 2.1 0 0 0 3 3l8-8a4.2 4.2 0 0 0-6-6l-8.3 8.3a6.3 6.3 0 0 0 9 9L20 16" fill="none" stroke="G" stroke-width="2.4" stroke-linecap="round"/>"##),
    // settings
    ("\u{E713}", 0xA5B4FC, r##"<g fill="G"><circle cx="12" cy="12" r="7.2"/><rect x="10.3" y="1.5" width="3.4" height="5" rx="1.2"/><rect x="10.3" y="17.5" width="3.4" height="5" rx="1.2"/><rect x="1.5" y="10.3" width="5" height="3.4" rx="1.2"/><rect x="17.5" y="10.3" width="5" height="3.4" rx="1.2"/><rect x="10.3" y="1.5" width="3.4" height="5" rx="1.2" transform="rotate(45 12 12)"/><rect x="10.3" y="17.5" width="3.4" height="5" rx="1.2" transform="rotate(45 12 12)"/><rect x="1.5" y="10.3" width="5" height="3.4" rx="1.2" transform="rotate(45 12 12)"/><rect x="17.5" y="10.3" width="5" height="3.4" rx="1.2" transform="rotate(45 12 12)"/></g><circle cx="12" cy="12" r="3.2" fill="D"/><circle cx="12" cy="12" r="1.4" fill="W" opacity=".7"/>"##),
    // history
    ("\u{E81C}", 0xA78BFA, r##"<circle cx="12.5" cy="12.5" r="9" fill="G"/><path d="M12.5 7.5v5.2l3.4 2.1" stroke="W" stroke-width="2" stroke-linecap="round" fill="none"/><path d="M2 6.5 4 10l3.4-1.6" stroke="D" stroke-width="1.8" fill="none" stroke-linecap="round"/>"##),
    // chat
    ("\u{E8BD}", 0x60A5FA, r##"<path d="M4 3.5h16a2.5 2.5 0 0 1 2.5 2.5v9.5a2.5 2.5 0 0 1-2.5 2.5h-9l-5 4v-4H4A2.5 2.5 0 0 1 1.5 15.5V6A2.5 2.5 0 0 1 4 3.5z" fill="G"/><circle cx="7.5" cy="11" r="1.4" fill="W"/><circle cx="12" cy="11" r="1.4" fill="W"/><circle cx="16.5" cy="11" r="1.4" fill="W"/>"##),
    // close
    ("\u{E711}", 0xFB7185, r##"<circle cx="12" cy="12" r="9.5" fill="G"/><path d="m8.3 8.3 7.4 7.4m0-7.4-7.4 7.4" stroke="W" stroke-width="2.2" stroke-linecap="round"/>"##),
    // folder
    ("\u{E8B7}", 0xFBBF24, r##"<path d="M2 6a2 2 0 0 1 2-2h5l2 2.5h9a2 2 0 0 1 2 2V18a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2z" fill="D"/><path d="M2 9.5a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2V18a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2z" fill="G"/><path d="M4.5 10h15" stroke="W" stroke-width="1.2" opacity=".5"/>"##),
    // save
    ("\u{E74E}", 0x818CF8, r##"<path d="M3 5a2 2 0 0 1 2-2h11.5L21 7.5V19a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" fill="G"/><rect x="7" y="3" width="8" height="5.5" rx="1" fill="D"/><rect x="6" y="13" width="12" height="8" rx="1.2" fill="W" opacity=".9"/><path d="M8.5 16h7M8.5 18.4h5" stroke="D" stroke-width="1.1" stroke-linecap="round"/>"##),
    // copy
    ("\u{E8C8}", 0x2DD4BF, r##"<rect x="8" y="2.5" width="13" height="15" rx="2.5" fill="D"/><rect x="3" y="6.5" width="13" height="15" rx="2.5" fill="G"/><path d="M6.5 11h6M6.5 14h6M6.5 17h4" stroke="W" stroke-width="1.3" stroke-linecap="round" opacity=".85"/>"##),
    // chip (local model)
    ("\u{E950}", 0xC084FC, r##"<g stroke="D" stroke-width="1.6" stroke-linecap="round"><path d="M8 1.5v3M12 1.5v3M16 1.5v3M8 19.5v3M12 19.5v3M16 19.5v3M1.5 8h3M1.5 12h3M1.5 16h3M19.5 8h3M19.5 12h3M19.5 16h3"/></g><rect x="4.5" y="4.5" width="15" height="15" rx="3" fill="G"/><rect x="8.5" y="8.5" width="7" height="7" rx="1.5" fill="W" opacity=".85"/>"##),
    // cloud
    ("\u{E753}", 0x7DD3FC, r##"<path d="M6.5 19A4.5 4.5 0 0 1 6 10a6.5 6.5 0 0 1 12.6 1.2A4 4 0 0 1 18 19z" fill="G"/><path d="M8.5 10.5a4.3 4.3 0 0 1 4-3" stroke="W" stroke-width="1.5" fill="none" stroke-linecap="round" opacity=".7"/>"##),
    // tool
    ("\u{E90F}", 0xFB923C, r##"<path d="M14.5 2.6a5.8 5.8 0 0 0-5.6 7.5L2.8 16.2a2.4 2.4 0 0 0 3.4 3.4l6.1-6.1a5.8 5.8 0 0 0 7.5-5.6l-3.3 3.3-3.2-.7-.7-3.2z" fill="G"/><circle cx="4.9" cy="17.6" r="1.1" fill="W"/>"##),
    // check
    ("\u{E73E}", 0x4ADE80, r##"<circle cx="12" cy="12" r="10" fill="G"/><path d="m7.2 12.4 3.2 3.2 6.6-7" stroke="W" stroke-width="2.4" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"##),
    // warning
    ("\u{E7BA}", 0xFBBF24, r##"<path d="M10.3 3.2a2 2 0 0 1 3.4 0l8.6 15a2 2 0 0 1-1.7 3H3.4a2 2 0 0 1-1.7-3z" fill="G"/><path d="M12 9v5" stroke="D" stroke-width="2.4" stroke-linecap="round"/><circle cx="12" cy="17.6" r="1.4" fill="D"/>"##),
    // info
    ("\u{E946}", 0x60A5FA, r##"<circle cx="12" cy="12" r="10" fill="G"/><path d="M12 11v6" stroke="W" stroke-width="2.4" stroke-linecap="round"/><circle cx="12" cy="7.5" r="1.5" fill="W"/>"##),
    // sidebar
    ("\u{E700}", 0x94A3B8, r##"<rect x="2" y="4" width="20" height="16" rx="3" fill="G"/><rect x="4" y="6" width="6" height="12" rx="1.5" fill="W" opacity=".85"/><path d="M13 9h6M13 12h6M13 15h4" stroke="D" stroke-width="1.3" stroke-linecap="round"/>"##),
    // spark
    ("\u{E945}", 0xFDE047, r##"<path d="M12 1.5c.6 5.2 2.3 7.6 9.5 9-7.2 1.4-8.9 3.8-9.5 9-.6-5.2-2.3-7.6-9.5-9 7.2-1.4 8.9-3.8 9.5-9z" fill="G"/><path d="M19 15.5c.2 1.8.8 2.6 3 3-2.2.4-2.8 1.2-3 3-.2-1.8-.8-2.6-3-3 2.2-.4 2.8-1.2 3-3z" fill="W" opacity=".9"/>"##),
    // delete
    ("\u{E74D}", 0xF87171, r##"<rect x="3" y="4.5" width="18" height="3" rx="1.5" fill="D"/><rect x="9" y="2" width="6" height="3" rx="1.2" fill="D"/><path d="M5 8.5h14l-1.2 11.6a2 2 0 0 1-2 1.9H8.2a2 2 0 0 1-2-1.9z" fill="G"/><path d="M10 11.5v7M14 11.5v7" stroke="W" stroke-width="1.5" stroke-linecap="round" opacity=".85"/>"##),
    // search
    ("\u{E721}", 0x93C5FD, r##"<path d="m15.5 15.5 6 6" stroke="D" stroke-width="3" stroke-linecap="round"/><circle cx="10" cy="10" r="7.5" fill="G"/><circle cx="10" cy="10" r="4.8" fill="W" opacity=".3"/><path d="M6.8 8.4a3.6 3.6 0 0 1 2.8-2.4" stroke="W" stroke-width="1.5" stroke-linecap="round" fill="none"/>"##),
    // brain
    ("\u{EA80}", 0xF472B6, r##"<path d="M11.2 3.5a3.5 3.5 0 0 0-6.4 1.9A3.6 3.6 0 0 0 2.5 9a3.7 3.7 0 0 0 .6 6.2 3.7 3.7 0 0 0 4.4 4.9 3.4 3.4 0 0 0 3.7.9z" fill="G"/><path d="M12.8 3.5a3.5 3.5 0 0 1 6.4 1.9A3.6 3.6 0 0 1 21.5 9a3.7 3.7 0 0 1-.6 6.2 3.7 3.7 0 0 1-4.4 4.9 3.4 3.4 0 0 1-3.7.9z" fill="G"/><path d="M7 9.5c1.5 0 2.5 1 2.5 2.5M17 9.5c-1.5 0-2.5 1-2.5 2.5M7.5 15.5c1.2 0 2 .5 2.5 1.5M16.5 15.5c-1.2 0-2 .5-2.5 1.5" stroke="W" stroke-width="1.3" fill="none" stroke-linecap="round" opacity=".8"/>"##),
    // side chat
    ("\u{E8A0}", 0xF9A8D4, r##"<path d="M3.5 2.5h11a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2H9l-3.5 3v-3h-2a2 2 0 0 1-2-2v-7a2 2 0 0 1 2-2z" fill="D"/><path d="M10.5 9.5h10a2 2 0 0 1 2 2v6.5a2 2 0 0 1-2 2h-1.5v3l-3.5-3h-5a2 2 0 0 1-2-2v-6.5a2 2 0 0 1 2-2z" fill="G"/><path d="M12 13.5h7M12 16.3h4.5" stroke="W" stroke-width="1.3" stroke-linecap="round"/>"##),
    // upload
    ("\u{E898}", 0x4ADE80, r##"<path d="M3 15v3.5A2.5 2.5 0 0 0 5.5 21h13a2.5 2.5 0 0 0 2.5-2.5V15" stroke="D" stroke-width="2.2" fill="none" stroke-linecap="round"/><path d="M12 2.5 6.5 8.5H10V16h4V8.5h3.5z" fill="G"/>"##),
    // download
    ("\u{E896}", 0x60A5FA, r##"<path d="M3 15v3.5A2.5 2.5 0 0 0 5.5 21h13a2.5 2.5 0 0 0 2.5-2.5V15" stroke="D" stroke-width="2.2" fill="none" stroke-linecap="round"/><path d="M12 17.5 6.5 11.5H10V3h4v8.5h3.5z" fill="G"/>"##),
    // mic
    ("\u{E720}", 0xFB7185, r##"<rect x="8" y="2" width="8" height="13" rx="4" fill="G"/><path d="M5 11a7 7 0 0 0 14 0M12 18v4M8.5 22h7" stroke="D" stroke-width="2" fill="none" stroke-linecap="round"/><rect x="9.8" y="4" width="1.6" height="6" rx=".8" fill="W" opacity=".6"/>"##),
    // back
    ("\u{E72B}", 0x94A3B8, r##"<circle cx="12" cy="12" r="10" fill="G"/><path d="M13.5 7 8.5 12l5 5M9 12h7" stroke="W" stroke-width="2.2" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"##),
    // file
    ("\u{E8A5}", 0x93C5FD, r##"<path d="M5 3.5a2 2 0 0 1 2-2h7l5.5 5.5v13.5a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2z" fill="G"/><path d="M14 1.5V6a1 1 0 0 0 1 1h4.5" fill="D"/><path d="M8.5 12h7M8.5 15h7M8.5 18h4.5" stroke="W" stroke-width="1.3" stroke-linecap="round" opacity=".85"/>"##),
    // dashboard
    ("\u{E9D9}", 0xA78BFA, r##"<rect x="2.5" y="2.5" width="8.5" height="10.5" rx="2" fill="G"/><rect x="13" y="2.5" width="8.5" height="6.5" rx="2" fill="#F472B6"/><rect x="2.5" y="15" width="8.5" height="6.5" rx="2" fill="#60A5FA"/><rect x="13" y="11" width="8.5" height="10.5" rx="2" fill="#4ADE80"/>"##),
    // look at my screen
    ("\u{E7B3}", 0x34D399, r##"<rect x="1.5" y="3" width="21" height="14" rx="2.5" fill="D"/><rect x="3.3" y="4.8" width="17.4" height="10.4" rx="1.4" fill="G"/><path d="M5 13l4-4 3 3 2.5-2.5L19 14" stroke="W" stroke-width="1.3" fill="none" stroke-linejoin="round" opacity=".85"/><path d="M9 21h6M12 17v4" stroke="D" stroke-width="2" stroke-linecap="round"/>"##),
    // open a website
    ("\u{E774}", 0x60A5FA, r##"<circle cx="12" cy="12" r="10" fill="G"/><g stroke="W" stroke-width="1.3" fill="none" opacity=".9"><ellipse cx="12" cy="12" rx="4.2" ry="10"/><path d="M2.5 9h19M2.5 15h19M12 2v20"/></g>"##),
    // summarize a video
    ("\u{E714}", 0xF472B6, r##"<rect x="1.5" y="4.5" width="15" height="15" rx="3" fill="G"/><path d="m16.5 10 5-3v10l-5-3z" fill="D"/><path d="M7 9.2v5.6l4.6-2.8z" fill="W"/>"##),
    // window: minimize, maximize, restore, close
    ("\u{E921}", 0xFBBF24, r##"<rect x="4" y="11" width="16" height="3.2" rx="1.6" fill="G"/>"##),
    ("\u{E922}", 0x4ADE80, r##"<rect x="4" y="4" width="16" height="16" rx="3.5" fill="none" stroke="G" stroke-width="2.4"/><rect x="5.5" y="5.5" width="13" height="3.2" rx="1.2" fill="G"/>"##),
    ("\u{E923}", 0x4ADE80, r##"<rect x="8" y="3.5" width="12.5" height="12.5" rx="3" fill="none" stroke="D" stroke-width="2"/><rect x="3.5" y="8" width="12.5" height="12.5" rx="3" fill="none" stroke="G" stroke-width="2.4"/>"##),
    ("\u{E8BB}", 0xF87171, r##"<path d="m5.5 5.5 13 13m0-13-13 13" stroke="G" stroke-width="2.6" stroke-linecap="round"/>"##),
    // quote
    ("\u{E9B1}", 0xC4B5FD, r##"<path d="M3 13.5C3 8.5 5.5 5.6 9.5 4.5l.8 1.6C8 7.1 7 8.6 6.9 10.5H10v8H3z" fill="G"/><path d="M13 13.5c0-5 2.5-7.9 6.5-9l.8 1.6c-2.3 1-3.3 2.5-3.4 4.4H20v8h-7z" fill="G"/>"##),
    // learning (book)
    ("\u{E82D}", 0xFBBF24, r##"<path d="M2 5c3-1.5 6.3-1.5 10 .8V21c-3.7-2.3-7-2.3-10-.8z" fill="G"/><path d="M22 5c-3-1.5-6.3-1.5-10 .8V21c3.7-2.3 7-2.3 10-.8z" fill="D"/><path d="M4.5 9c2-.6 3.8-.4 5.3.4M4.5 12.5c2-.6 3.8-.4 5.3.4" stroke="W" stroke-width="1.2" stroke-linecap="round" opacity=".8"/>"##),
    // menus: rename (pencil)
    ("\u{E70F}", 0xFCD34D, r##"<path d="M15.2 3.6a2.2 2.2 0 0 1 3.1 0l2.1 2.1a2.2 2.2 0 0 1 0 3.1L9.6 19.6 3.5 21l1.4-6.1z" fill="G"/><path d="m13.5 5.3 5.2 5.2" stroke="D" stroke-width="1.6"/><path d="m4.9 14.9 4.7 4.7" stroke="W" stroke-width="1.2" opacity=".55"/><path d="M15.6 5.5 17 4.1" stroke="W" stroke-width="1.4" stroke-linecap="round" opacity=".7"/>"##),
    // pin
    ("\u{E718}", 0xFB923C, r##"<path d="M9 2.5h6l-.8 6.2 3.8 3.6v1.9H6v-1.9l3.8-3.6z" fill="G"/><path d="M12 14.2v7.3" stroke="D" stroke-width="2.2" stroke-linecap="round"/><path d="M10.6 4.2 10.2 8" stroke="W" stroke-width="1.3" stroke-linecap="round" opacity=".6"/>"##),
    // unpin
    ("\u{E77A}", 0x94A3B8, r##"<path d="M9 2.5h6l-.8 6.2 3.8 3.6v1.9H6v-1.9l3.8-3.6z" fill="G" opacity=".75"/><path d="M12 14.2v7.3" stroke="D" stroke-width="2.2" stroke-linecap="round"/><path d="m3.5 3.5 17 17" stroke="#FB7185" stroke-width="2.2" stroke-linecap="round"/>"##),
    // mark as unread (eye)
    ("\u{E890}", 0xA78BFA, r##"<path d="M1.8 12C4.3 7.2 7.9 5 12 5s7.7 2.2 10.2 7c-2.5 4.8-6.1 7-10.2 7S4.3 16.8 1.8 12z" fill="G"/><circle cx="12" cy="12" r="4" fill="D"/><circle cx="12" cy="12" r="1.8" fill="W" opacity=".9"/><circle cx="13.6" cy="10.4" r="1" fill="W"/>"##),
    // continue in a new chat (branch)
    ("\u{E8AB}", 0x34D399, r##"<circle cx="6" cy="5" r="2.8" fill="G"/><circle cx="6" cy="19" r="2.8" fill="G"/><circle cx="18" cy="8" r="2.8" fill="G"/><path d="M6 7.8v8.4M18 10.8c0 4-6 3.2-10.6 6.4" fill="none" stroke="D" stroke-width="2" stroke-linecap="round"/><circle cx="5.2" cy="4.2" r=".9" fill="W" opacity=".8"/>"##),
    // clear conversation (broom)
    ("\u{E894}", 0xF59E0B, r##"<path d="M14.5 2.8 17 4.2l-4 6.9-2.5-1.4z" fill="D"/><path d="M9.6 9.6 15.3 13c-.9 3.4-2.6 6.4-5 8.6L3 17.4c2.8-.6 5.4-3.6 6.6-7.8z" fill="G"/><path d="m6.2 18.8 2.6-3.3M9.4 20.4l2.2-3.6" stroke="D" stroke-width="1.3" stroke-linecap="round"/>"##),
    // plain text
    ("\u{E8D2}", 0xC4B5FD, r##"<path d="M3.2 19 8.4 4.8h2.4L16 19h-2.8l-1.2-3.5H7.2L6 19zM8 13.2h3.2L9.6 8.4z" fill="G"/><path d="M15.5 10.5h5.3M15.5 14.5h5.3M17.5 18.5h3.3" stroke="D" stroke-width="2" stroke-linecap="round"/>"##),
    // open file
    ("\u{E8E5}", 0x38BDF8, r##"<path d="M5 2.5h9l5 5V21a.5.5 0 0 1-.5.5h-13.5A1 1 0 0 1 4 20.5V3.5a1 1 0 0 1 1-1z" fill="G"/><path d="M14 2.5v5h5" fill="D"/><path d="M8.5 15.5 15 9m0 0h-4.2M15 9v4.2" stroke="W" stroke-width="1.8" stroke-linecap="round" fill="none"/>"##),
    // edit and send again
    ("\u{E72C}", 0x818CF8, r##"<path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3" fill="none" stroke="G" stroke-width="2.6" stroke-linecap="round"/><path d="M20.5 3.5v5.5H15z" fill="G"/><circle cx="12" cy="12" r="2" fill="W" opacity=".8"/>"##),
    // open the working folder in a new window
    ("\u{E8A7}", 0x60A5FA, r##"<rect x="2.5" y="4" width="15" height="15" rx="3" fill="none" stroke="D" stroke-width="2"/><rect x="2.5" y="4" width="15" height="4" rx="2" fill="G"/><path d="M13 11 21 3m0 0h-5m5 0v5" stroke="G" stroke-width="2.2" stroke-linecap="round" fill="none"/>"##),
];

fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

fn css(c: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// The icon's own colour (also for glyphs without a drawing).
pub fn color(glyph: &str) -> Color32 {
    SET.iter().find(|s| s.0 == glyph).map(|s| hex(s.1)).unwrap_or(Color32::from_rgb(0xC7, 0xD2, 0xFE))
}

fn svg(glyph: &str) -> Option<String> {
    let (_, c, body) = SET.iter().find(|s| s.0 == glyph)?;
    let c = hex(*c);
    let light = css(mix(c, Color32::WHITE, 0.45));
    let dark = css(mix(c, Color32::BLACK, 0.45));
    let body = body.replace("\"G\"", "\"url(#g)\"").replace("\"D\"", &format!("\"{dark}\"")).replace("\"W\"", "\"#FFFFFF\"");
    Some(format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><defs><linearGradient id="g" x1="0" y1="0" x2="0.35" y2="1"><stop offset="0" stop-color="{light}"/><stop offset="1" stop-color="{main}"/></linearGradient></defs>{body}</svg>"##,
        main = css(c)
    ))
}

static CACHE: Mutex<Option<HashMap<(String, u32), Option<egui::TextureHandle>>>> = Mutex::new(None);

/// The drawing as a texture, rendered once per size.
pub fn texture(ctx: &egui::Context, glyph: &str, px: u32) -> Option<egui::TextureHandle> {
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let map = cache.get_or_insert_with(HashMap::new);
    let key = (glyph.to_string(), px);
    if let Some(t) = map.get(&key) {
        return t.clone();
    }
    let tex = svg(glyph).and_then(|s| {
        use resvg::usvg::{self, TreeParsing};
        let tree = usvg::Tree::from_str(&s, &usvg::Options::default()).ok()?;
        let mut pix = resvg::tiny_skia::Pixmap::new(px, px)?;
        let k = px as f32 / 24.0;
        resvg::Tree::from_usvg(&tree).render(resvg::tiny_skia::Transform::from_scale(k, k), &mut pix.as_mut());
        let img = egui::ColorImage::from_rgba_premultiplied([px as usize, px as usize], pix.data());
        Some(ctx.load_texture(format!("icon-{}-{px}", glyph.escape_unicode()), img, egui::TextureOptions::LINEAR))
    });
    map.insert(key, tex.clone());
    tex
}

/// Paints the icon centred in `rect` at `size` points: the drawing, or the glyph in its colour.
pub fn paint(ui: &egui::Ui, rect: egui::Rect, glyph: &str, size: f32, tint: Option<Color32>) {
    let px = (size * ui.ctx().pixels_per_point() * 1.5).round().clamp(16.0, 128.0) as u32;
    let r = egui::Rect::from_center_size(rect.center(), egui::vec2(size, size));
    if let Some(t) = texture(ui.ctx(), glyph, px) {
        let c = tint.unwrap_or(Color32::WHITE);
        ui.painter().image(t.id(), r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), c);
    } else {
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::new(size * 0.85, crate::theme::icons()), tint.unwrap_or_else(|| color(glyph)));
    }
}
