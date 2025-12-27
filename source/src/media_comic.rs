use {
    crate::{
        media_comic_interface::Track,
        source_mangaupdates::{
            do_mangaupdates,
            SourceMangaupdates,
        },
        utils::{
            edit,
            ComicLanguage,
        },
    },
    aargvark::Aargvark,
    async_tempfile::TempDir,
    flowcontrol::{
        shed,
        superif,
    },
    loga::{
        ea,
        DebugDisplay,
        ErrContext,
        Log,
        ResultContext,
    },
    serde::{
        Deserialize,
        Serialize,
    },
    std::{
        collections::BTreeMap,
        path::PathBuf,
    },
    tokio::{
        fs::{
            read_dir,
            write,
        },
        process::Command,
    },
};

#[derive(Serialize, Deserialize)]
struct ComicInfo {
    #[serde(rename = "Writer", default)]
    writer: Option<String>,
    #[serde(rename = "Penciler", default)]
    penciler: Option<String>,
    #[serde(rename = "Inker", default)]
    inker: Option<String>,
    #[serde(rename = "Colorist", default)]
    colorist: Option<String>,
    #[serde(rename = "Leterer", default)]
    leterer: Option<String>,
    #[serde(rename = "CoverArtist", default)]
    coverartist: Option<String>,
    #[serde(rename = "Series", default)]
    series: Option<String>,
    #[serde(rename = "Number", default)]
    number: Option<String>,
    #[serde(rename = "LanguageISO", default)]
    language_iso: Option<String>,
    #[serde(rename = "Manga", default)]
    manga: Option<String>,
    #[serde(rename = "MangaUpdatesId", default)]
    id_mangaupdates: Option<String>,
}

#[derive(Aargvark)]
enum ComicSource {
    Mangaupdates(SourceMangaupdates),
}

#[derive(Aargvark)]
pub struct MediaComicArgs {
    language: Option<ComicLanguage>,
    lookup: Option<ComicSource>,
}

pub async fn do_comic(log: &Log, editor: &String, cwd: &PathBuf, args: MediaComicArgs) -> Result<(), loga::Error> {
    // Read existing
    let mut meta = BTreeMap::new();
    {
        let mut dir = read_dir(&cwd).await?;
        while let Some(e) = dir.next_entry().await.context("Error reading directory entry")? {
            match e.path().extension() {
                Some(e) => match e.to_string_lossy().as_ref() {
                    "cbz" | "cbr" | "cb7" => { },
                    _ => continue,
                },
                None => {
                    continue;
                },
            }
            let path = e.path();
            let mut c = Command::new("7zz");
            c.arg("e");
            c.arg(&path);
            c.arg("ComicInfo.xml");
            c.arg("-so");
            let out =
                c
                    .output()
                    .await
                    .context_with("Error reading current tags", ea!(path = path.dbg_str(), command = c.dbg_str()))?;
            if !out.status.success() {
                return Err(
                    loga::err_with(
                        "Error reading current tags",
                        ea!(path = path.dbg_str(), command = c.dbg_str(), output = out.dbg_str()),
                    ),
                );
            }
            let tags_raw = String::from_utf8(out.stdout).unwrap();
            let tags_raw = tags_raw.trim();
            meta.insert(path.clone(), (superif!({
                if tags_raw.is_empty() {
                    break 'bad;
                }
                let tags = match serde_xml_rs::from_str::<ComicInfo>(&tags_raw) {
                    Ok(v) => v,
                    Err(e) => {
                        log.log_err(
                            loga::WARN,
                            e.context_with(
                                "Error parsing file current tags",
                                ea!(path = path.dbg_str(), tags = tags_raw),
                            ),
                        );
                        break 'bad;
                    },
                };
                Some(Track {
                    album_name: tags.series,
                    author_name: tags
                        .writer
                        .or(tags.penciler)
                        .or(tags.inker)
                        .or(tags.colorist)
                        .or(tags.leterer)
                        .or(tags.coverartist),
                    index: tags.number.map(|x| x.to_string()),
                    id_mangaupdates: tags.id_mangaupdates,
                    rtl: tags.manga.as_ref().map(|x| x.as_str() == "Yes"),
                })
            } 'bad {
                None
            }), None));
        }
    }

    // Lookup new meta
    shed!{
        if let Some(lookup) = args.lookup {
            match lookup {
                ComicSource::Mangaupdates(args1) => {
                    do_mangaupdates(log, args1, args.language, &mut meta).await?;
                    break;
                },
            }
        }

        // Default meta
        let paths = meta.keys().cloned().collect::<Vec<_>>().into_iter();
        for (i, path) in paths.enumerate() {
            let path_meta = meta.get_mut(&path).unwrap();
            let album_name;
            let author_name;
            if path_meta.0.is_some() {
                album_name = None;
                author_name = None;
            } else {
                album_name = Some(format!(""));
                author_name = Some(format!(""));
            }
            path_meta.1 = Some(Track {
                album_name: album_name,
                author_name: author_name,
                id_mangaupdates: None,
                index: Some((i + 1).to_string()),
                rtl: None,
            });
        }
    }

    // User editing
    let meta = edit(log, editor, meta).await?;

    // Apply tags
    for (p, m) in meta {
        let xml_dir =
            TempDir::new().await.context_with("Error creating tmp dir for tag xml", ea!(file = p.dbg_str()))?;
        let tags = serde_xml_rs::to_string(&ComicInfo {
            series: m.album_name.clone(),
            writer: m.author_name.clone(),
            penciler: None,
            inker: None,
            colorist: None,
            leterer: None,
            coverartist: None,
            number: m.index.clone(),
            manga: m.rtl.map(|x| if x {
                format!("Yes")
            } else {
                format!("No")
            }),
            language_iso: args.language.map(|x| x.to_string()),
            id_mangaupdates: m.id_mangaupdates,
        }).unwrap();
        let info_path = xml_dir.join("ComicInfo.xml");
        write(&info_path, &tags)
            .await
            .context_with("Error writing xml tags to tmp file", ea!(path = info_path.dbg_str()))?;
        let mut c = Command::new("7zz");
        c.arg("a");
        c.arg(&p);
        c.arg(&info_path);
        let res = c.output().await.context_with("Error running 7zz", ea!(command = c.dbg_str()))?;
        if !res.status.success() {
            return Err(
                loga::err_with(
                    "Failed to set tags on file",
                    ea!(command = c.dbg_str(), res = res.dbg_str(), tags = tags),
                ),
            );
        }
    }
    return Ok(());
}
