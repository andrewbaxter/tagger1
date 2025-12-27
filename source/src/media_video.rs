use {
    crate::{
        media_video_interface::Track,
        source_tmdb::{
            do_tmdb,
            SourceTmdb,
        },
        utils::edit,
    },
    aargvark::Aargvark,
    async_tempfile::TempFile,
    flowcontrol::shed,
    loga::{
        ea,
        DebugDisplay,
        Log,
        ResultContext,
    },
    std::{
        collections::BTreeMap,
        ffi::OsStr,
        os::unix::ffi::OsStrExt,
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

mod mkv {
    use serde::{
        Deserialize,
        Serialize,
    };

    #[derive(Serialize, Deserialize)]
    pub struct TagsTagSimple {
        #[serde(rename = "Name")]
        pub key: String,
        #[serde(rename = "String")]
        pub value: String,
    }

    #[derive(Serialize, Deserialize)]
    pub struct TagsTagTargets {
        #[serde(rename = "TargetType", default, skip_serializing_if = "Option::is_none")]
        pub key: Option<String>,
        #[serde(rename = "TargetTypeValue", default, skip_serializing_if = "Option::is_none")]
        pub value: Option<usize>,
    }

    #[derive(Serialize, Deserialize)]
    pub struct TagsTag {
        #[serde(rename = "Targets")]
        pub scope: TagsTagTargets,
        #[serde(rename = "Simple")]
        pub tags: Vec<TagsTagSimple>,
    }

    #[derive(Serialize, Deserialize)]
    pub struct Tags {
        #[serde(rename = "Tag")]
        pub tags: Vec<TagsTag>,
    }
}

#[derive(Aargvark)]
enum VideoSource {
    Tmdb(SourceTmdb),
}

#[derive(Aargvark)]
pub struct MediaVideoArgs {
    lookup: Option<VideoSource>,
}

pub async fn do_video(log: &Log, editor: &String, cwd: &PathBuf, args: MediaVideoArgs) -> Result<(), loga::Error> {
    // Read current metadata, list tracks
    let mut meta = BTreeMap::new();
    {
        let mut dir = read_dir(&cwd).await?;
        while let Some(e) = dir.next_entry().await.context("Error reading directory entry")? {
            if e.path().extension() != Some(OsStr::from_bytes("mkv".as_bytes())) {
                continue;
            }
            let path = e.path();
            let mut c = Command::new("mkvextract");
            c.arg(&path);
            c.arg("tags");
            c.arg("-");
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
            let tags =
                serde_xml_rs::from_str::<mkv::Tags>(
                    &tags_raw,
                ).context_with("Error parsing file current tags", ea!(path = path.dbg_str(), tags = tags_raw))?;
            let mut album_name = None;
            let mut index = None;
            let mut tmdb = None;
            let mut name = None;
            for tag_level in tags.tags {
                let Some(scope) = tag_level.scope.key else {
                    continue;
                };
                match scope.as_str() {
                    "COLLECTION" => {
                        for kv in tag_level.tags {
                            match kv.key.as_str() {
                                "TITLE" => {
                                    album_name = Some(kv.value);
                                },
                                "TMDB" => {
                                    tmdb = Some(kv.value);
                                },
                                _ => { },
                            }
                        }
                    },
                    "ALBUM" | "OPERA" | "CONCERT" | "MOVIE" | "EPISODE" => {
                        for kv in tag_level.tags {
                            match kv.key.as_str() {
                                "TITLE" => {
                                    name = Some(kv.value);
                                },
                                "PART_NUMBER" => {
                                    index = Some(kv.value);
                                },
                                _ => { },
                            }
                        }
                    },
                    _ => { },
                }
            }
            meta.insert(path, (Some(Track {
                album_name: album_name,
                index: index,
                name: name,
                tmdb: tmdb,
            }), None));
        }
    }

    // Lookup external meta
    shed!{
        if let Some(lookup) = args.lookup {
            match lookup {
                VideoSource::Tmdb(args1) => {
                    do_tmdb(log, cwd, args1, &mut meta).await?;
                    break;
                },
            }
        }

        // Default meta
        let paths = meta.keys().cloned().collect::<Vec<_>>().into_iter();
        for (i, path) in paths.enumerate() {
            let path_meta = meta.get_mut(&path).unwrap();
            let album_name;
            let name;
            if path_meta.0.is_some() {
                album_name = None;
                name = None;
            } else {
                album_name = Some(format!(""));
                name = Some(format!(""));
            }
            path_meta.1 = Some(Track {
                album_name: album_name,
                name: name,
                index: Some((i + 1).to_string()),
                tmdb: None,
            });
        }
    }

    // Edit
    let meta = edit(log, editor, meta).await?;

    // Apply
    for (p, m) in meta {
        let xml_f =
            TempFile::new().await.context_with("Error creating tmp file for tag xml", ea!(file = p.dbg_str()))?;
        let mut album_name_tags = vec![];
        if let Some(album_name) = m.album_name {
            album_name_tags.push(mkv::TagsTagSimple {
                key: "TITLE".to_string(),
                value: album_name,
            });
        }
        if let Some(tmdb) = m.tmdb {
            album_name_tags.push(mkv::TagsTagSimple {
                key: "TMDB".to_string(),
                value: tmdb,
            });
        }
        let mut track_tags = vec![];
        if let Some(name) = m.name {
            track_tags.push(mkv::TagsTagSimple {
                key: "TITLE".to_string(),
                value: name,
            });
        }
        if let Some(index) = m.index {
            track_tags.push(mkv::TagsTagSimple {
                key: "PART_NUMBER".to_string(),
                value: index,
            });
        }
        let tags = serde_xml_rs::to_string(&mkv::Tags { tags: vec![
            //. .
            mkv::TagsTag {
                scope: mkv::TagsTagTargets {
                    key: Some("COLLECTION".to_string()),
                    value: Some(70),
                },
                tags: album_name_tags,
            },
            mkv::TagsTag {
                scope: mkv::TagsTagTargets {
                    key: Some("EPISODE".to_string()),
                    value: Some(50),
                },
                tags: track_tags,
            }
        ] }).unwrap();
        write(&xml_f.file_path(), &tags)
            .await
            .context_with("Error writing xml tags to tmp file", ea!(path = xml_f.file_path().dbg_str()))?;
        let mut c = Command::new("mkvpropedit");
        c.arg(&p);
        c.arg("--tags");
        c.arg(format!("global:{}", xml_f.file_path().to_string_lossy()));
        let res = c.output().await.context_with("Error running mkvpropedit", ea!(command = c.dbg_str()))?;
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
