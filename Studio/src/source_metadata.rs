//! Source-specific catalog identity follows the Python RC2 adapter conventions.
//! Never infer a target manufacturer from the universal JP1 donor remote.
use crate::{
    catalog::Model,
    discovery::{category, clean},
    Result,
};
use std::path::Path;
pub fn jp1_category(s: &str) -> Option<&'static str> {
    Some(match s.to_lowercase().as_str() {
        "a_c" => "Air Conditioners",
        "audio" => "Audio",
        "audio_video selectors" => "AV Selectors",
        "cd" => "CD",
        "cable" => "Cable",
        "car stereos" => "Car Stereos",
        "combo audio systems" => "Combo Audio Systems",
        "dvd (blu-ray)" => "Blu-ray",
        "dvd (standard)" => "DVD",
        "dvd _ vcr combo units" => "DVD / VCR Combos",
        "dvr_pvr" => "DVR/PVR",
        "digital cameras" => "Digital Cameras",
        "digital picture frames" => "Digital Picture Frames",
        "digital stbs" => "Digital STBs",
        "fans" => "Fans",
        "htpc - media centers" | "media players" => "Media Players",
        "home automation" => "Home Automation",
        "keyboards" => "Keyboards",
        "laser disc" => "Laser Disc",
        "mp3 players" => "MP3 Players",
        "minidisc & dat" => "MiniDisc & DAT",
        "misc" => "Misc",
        "projectors" => "Projectors",
        "satellite radio" => "Satellite Radio",
        "satellite" => "Satellite",
        "security systems" => "Security Systems",
        "soundbars" => "SoundBars",
        "tv combos" => "TV Combos",
        "tv" => "TVs",
        "tape" => "Tape",
        "toys" => "Toys",
        "uei official" => "UEI Official",
        "vcr" => "VCRs",
        "wav files" => "WAV Files",
        _ => return None,
    })
}
const MAKERS:&str="Bang & Olufsen|Bowers & Wilkins|Harman Kardon|Bose|Acoustic Research|ADC|Acer|Aiwa|Akai|Amazon|Onn|Anker|Apple|Arcam|Arris|Asus|Audiovox|BenQ|Blaupunkt|Boston Acoustics|Broksonic|Bush|Cambridge Audio|Cisco|Coby|Comcast|Creative|Daewoo|Denon|DirecTV|Dish|D-Link|Epson|Emerson|Fisher|Foxtel|Fujitsu|Funai|GE|Goldstar|Google|Grundig|Haier|Hisense|Hitachi|Humax|Hyundai|Insignia|Integra|JBL|JVC|Kenwood|Koss|LG|Loewe|Logitech|Magnavox|Marantz|Matsushita|Medion|Memorex|Microsoft|Mitsubishi|Motorola|NAD|Nakamichi|NEC|Netgear|Nikon|Nokia|Nvidia|Onkyo|Oppo|Optoma|Orion|Panasonic|Philips|Pioneer|Polk Audio|Polk|Proscan|RCA|Roku|Rotel|Samsung|Sansui|Sanyo|Scientific Atlanta|Sears|Sharp|Sherwood|Sky|Sonos|Sony|Sylvania|Tatung|TCL|Technics|Thomson|TiVo|Toshiba|Vizio|ViewSonic|Westinghouse|Xbox|Xiaomi|Yamaha|Zenith";
fn prefix(s: &str) -> (Option<String>, String) {
    let s = clean(s).trim_start_matches([' ', '-']).to_owned();
    let lower = s.to_ascii_lowercase();
    let aliases = [
        ("harman/kardon", "Harman Kardon"),
        ("harman-kardon", "Harman Kardon"),
        ("b&o", "Bang & Olufsen"),
        ("b&w", "Bowers & Wilkins"),
        ("hewlett packard", "HP"),
        ("hewlett-packard", "HP"),
        ("hp", "HP"),
        ("lg electronics", "LG"),
    ];
    let mut names: Vec<_> = MAKERS
        .split('|')
        .map(|m| (m.to_ascii_lowercase(), m))
        .collect();
    names.extend(aliases.iter().map(|(a, b)| (a.to_string(), *b)));
    names.sort_by_key(|(a, _)| std::cmp::Reverse(a.len()));
    for (a, b) in names {
        if lower.starts_with(&a)
            && lower[a.len()..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_ascii_alphanumeric())
        {
            return (
                Some(b.into()),
                s[a.len()..]
                    .trim_start_matches([' ', '-', ':', '_', '/'])
                    .into(),
            );
        }
    }
    (None, s)
}
pub fn jp1_identity(
    path: &str,
    description: &str,
    manufacturer: &str,
) -> Result<(String, String, String)> {
    let cat = path
        .split('/')
        .next()
        .and_then(jp1_category)
        .ok_or("Unrecognized JP1 device category")?;
    let title = clean(
        Path::new(path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Unknown"),
    );
    let (fb, fm) = prefix(&title);
    let (db, dm) = prefix(description);
    let manufacturer = clean(manufacturer);
    let brand = if !manufacturer.is_empty() {
        prefix(&manufacturer).0.unwrap_or(manufacturer)
    } else {
        fb.clone()
            .or(db.clone())
            .unwrap_or_else(|| "Unknown".into())
    };
    let mut model = if fb.is_some() { fm } else { title.clone() };
    if model.is_empty()
        || ["remote", "device upgrade", "upgrade", "tv"]
            .contains(&model.to_ascii_lowercase().as_str())
    {
        if !description.trim().is_empty() {
            model = if db.as_deref() == Some(&brand) {
                dm
            } else {
                clean(description)
            }
        }
    }
    if model.is_empty() {
        model = title;
    }
    Ok((cat.into(), brand, model))
}
/// Archives have a single GitHub root directory; local archives may omit it.
pub fn accepted_entry<'a>(key: &str, path: &'a str, strip_root: bool) -> Option<&'a str> {
    if path.starts_with('/')
        || path.contains(['\\', ':'])
        || path
            .split('/')
            .any(|p| p == ".." || p == "." || p.is_empty())
    {
        return None;
    }
    let relative = if strip_root {
        path.split_once('/')?.1
    } else {
        path
    };
    let parts: Vec<_> = relative.split('/').collect();
    let stem = Path::new(relative).file_stem()?.to_str()?;
    let ext = Path::new(relative)
        .extension()?
        .to_str()?
        .to_ascii_lowercase();
    let yes = match key {
        "community" => ext == "ir" && parts.len() >= 3,
        "official" => ext == "ir" && parts.len() >= 6 && parts[..2] == ["database", "categories"],
        "irdb" => ext == "csv" && parts.len() >= 4 && parts[0] == "codes",
        "lirc" => {
            ["conf", "lirc", "lircd"].contains(&ext.as_str())
                && parts[0] == "remotes"
                && parts.len() >= 3
        }
        "girr" => ["girr", "xml"].contains(&ext.as_str()) && parts[0].eq_ignore_ascii_case("Girr"),
        "smartir" => {
            ext == "json"
                && parts.len() >= 3
                && parts[0] == "codes"
                && stem.bytes().all(|b| b.is_ascii_digit())
        }
        "irplus" => ["xml", "irplus"].contains(&ext.as_str()),
        "jp1" => {
            ["rmdu", "txt"].contains(&ext.as_str())
                && parts.len() >= 2
                && jp1_category(parts[0]).is_some()
        }
        "openinfrared" => ["json", "ir"].contains(&ext.as_str()),
        _ => false,
    };
    yes.then_some(relative)
}
pub fn classify(key: &str, path: &str, m: &mut Model) {
    let bits: Vec<_> = path.split('/').collect();
    let stem = Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(&m.model)
        .to_owned();
    match key {
        "community"
            if bits.len() >= 6
                && bits[0].trim_matches('_').eq_ignore_ascii_case("converted")
                && bits[1].eq_ignore_ascii_case("csv") =>
        {
            m.brand = clean(bits[bits.len() - 3]);
            m.category = category(bits[bits.len() - 2]);
            m.model = format!("{} (code set)", clean(&stem));
        }
        "community" if bits.len() >= 3 => {
            m.category = category(bits[0]);
            m.brand = clean(bits[1]);
            m.model = clean(&stem);
        }
        "official" if bits.len() >= 6 => {
            m.category = category(bits[2]);
            m.brand = clean(bits[3]);
            m.model = clean(bits[4]);
        }
        "irdb" if bits.len() >= 4 => {
            m.brand = clean(bits[1]);
            m.category = category(bits[2]);
            m.model = format!("{} (code set)", clean(&stem));
        }
        "lirc" if bits.len() >= 3 => {
            m.brand = clean(bits[bits.len() - 2]);
            m.category = "Imported".into();
        }
        "girr" if bits.len() >= 4 => {
            m.category = category(bits[1]);
            m.brand = clean(bits[2]);
        }
        _ => {
            m.category = category(&m.category);
            m.brand = clean(&m.brand);
        }
    }
}
