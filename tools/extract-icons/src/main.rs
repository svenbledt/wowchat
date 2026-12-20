//! Writes the class icons from WoW client MPQs as PNGs: `extract-icons <out-dir> <mpq>...`
//! (later MPQs win), or `extract-icons --list <mpq>...` to only print what is there.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, bail};
use wow_mpq::Archive;

/// Lower-cased file stem → (is the 128 px variant, archive, name inside the archive).
type Found = BTreeMap<String, (bool, PathBuf, String)>;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (list_only, out, mpqs) = match args.split_first() {
        Some((flag, rest)) if flag == "--list" => (true, None, rest),
        Some((out, rest)) => (false, Some(PathBuf::from(out)), rest),
        None => bail!("usage: extract-icons <out-dir> <mpq>... | --list <mpq>..."),
    };
    if mpqs.is_empty() {
        bail!("no MPQ given");
    }
    let mut found = Found::new();
    for mpq in mpqs {
        scan(Path::new(mpq), &mut found)?;
    }
    for (slug, (big, mpq, name)) in &found {
        if list_only {
            println!("{slug}\t{}\t{name}\t{}", if *big { "128" } else { "small" }, mpq.display());
            continue;
        }
        let Some(dir) = &out else { continue };
        let mut archive = Archive::open(mpq).with_context(|| format!("open {}", mpq.display()))?;
        let bytes = archive.read_file(name).with_context(|| format!("read {name}"))?;
        let blp = wow_blp::parser::load_blp_from_buf(&bytes).map_err(|e| anyhow::anyhow!("{name}: {e}"))?;
        let image = wow_blp::convert::blp_to_image(&blp, 0).map_err(|e| anyhow::anyhow!("{name}: {e}"))?;
        std::fs::create_dir_all(dir)?;
        let path = dir.join(format!("{slug}.png"));
        image.save(&path).with_context(|| format!("write {}", path.display()))?;
        println!("{}", path.display());
    }
    Ok(())
}

fn scan(mpq: &Path, found: &mut Found) -> anyhow::Result<()> {
    let mut archive = Archive::open(mpq).with_context(|| format!("open {}", mpq.display()))?;
    for entry in archive.list().with_context(|| format!("list {}", mpq.display()))? {
        let lower = entry.name.to_lowercase().replace('/', "\\");
        let Some(file) = lower.strip_prefix("interface\\icons\\") else { continue };
        let Some(stem) = file.strip_suffix(".blp") else { continue };
        let (big, slug) = if let Some(s) = stem.strip_prefix("classicon128_") {
            (true, s)
        } else if let Some(s) = stem.strip_prefix("classicon_") {
            (false, s)
        } else {
            continue;
        };
        let keep = found.get(slug).is_none_or(|(had_big, _, _)| big || !had_big);
        if keep {
            found.insert(slug.to_owned(), (big, mpq.to_path_buf(), entry.name.clone()));
        }
    }
    Ok(())
}
