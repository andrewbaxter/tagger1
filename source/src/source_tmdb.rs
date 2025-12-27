use {
    crate::{
        media_video_interface::Track,
        utils::{
            ask,
            env_var,
        },
    },
    aargvark::Aargvark,
    http::Uri,
    htwrap::htreq,
    loga::{
        ea,
        DebugDisplay,
        Log,
        ResultContext,
    },
    serde::Deserialize,
    serde_json::json,
    std::{
        collections::{
            BTreeMap,
            HashMap,
        },
        path::PathBuf,
        str::FromStr,
        time::Duration,
    },
    tokio::{
        fs::write,
        time::sleep,
    },
};

#[derive(Deserialize)]
struct TmdbConfigImages {
    base_url: String,
}

#[derive(Deserialize)]
struct TmdbConfig {
    images: TmdbConfigImages,
}

#[derive(Aargvark)]
pub struct SourceTmdb {
    search_text: String,
    season: Option<usize>,
}

async fn tmdb_download_image(
    log: &Log,
    headers: &HashMap<String, String>,
    cwd: &PathBuf,
    config_res: &TmdbConfig,
    poster_path: &str,
) -> Result<(), loga::Error> {
    let cover_path =
        cwd.join("cover").with_extension(PathBuf::from(poster_path.to_string()).extension().unwrap_or_default());
    if cover_path.exists() {
        return Ok(());
    }
    let cover_url = Uri::from_str(&format!("{}original{}", config_res.images.base_url, poster_path)).unwrap();
    sleep(Duration::from_millis(100)).await;
    write(
        &cover_path,
        htreq::get(&log, &mut htreq::connect(&cover_url).await?, &cover_url, &headers, 50_000_000).await?,
    )
        .await
        .context_with("Error writing cover", ea!(path = cover_path.dbg_str()))?;
    return Ok(());
}

fn mkv_tag_tmdb_movie_id(id: usize) -> String {
    return format!("movie/{}", id);
}

fn mkv_tag_tmdb_tv_id(id: usize) -> String {
    return format!("tv/{}", id);
}

pub async fn do_tmdb(
    log: &Log,
    cwd: &PathBuf,
    args: SourceTmdb,
    meta: &mut BTreeMap<PathBuf, (Option<Track>, Option<Track>)>,
) -> Result<(), loga::Error> {
    let headers =
        [
            ("Authorization".to_string(), format!("Bearer {}", env_var("TMDB_TOKEN")?)),
            ("Accept".to_string(), "application/json".to_string()),
        ]
            .into_iter()
            .collect::<HashMap<_, _>>();
    let config_res = {
        let url = Uri::from_str("https://api.themoviedb.org/3/configuration").unwrap();
        sleep(Duration::from_millis(100)).await;
        htreq::get_json::<TmdbConfig>(&log, &mut htreq::connect(&url).await?, &url, &headers, usize::MAX).await?
    };

    #[derive(Deserialize, Clone, Debug)]
    #[serde(rename_all = "snake_case")]
    enum TmdbSearchResultElementType {
        Tv,
        Movie,
        Person,
    }

    impl std::fmt::Display for TmdbSearchResultElementType {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                TmdbSearchResultElementType::Tv => "tv",
                TmdbSearchResultElementType::Movie => "movie",
                TmdbSearchResultElementType::Person => "person",
            }.fmt(f)
        }
    }

    #[derive(Deserialize, Clone)]
    struct TmdbSearchResultElement {
        id: usize,
        name: Option<String>,
        title: Option<String>,
        release_date: Option<String>,
        first_air_date: Option<String>,
        media_type: TmdbSearchResultElementType,
    }

    #[derive(Deserialize)]
    struct TmdbSearchRes {
        results: Vec<TmdbSearchResultElement>,
        total_pages: usize,
    }

    let mut search_res = vec![];
    let mut total_pages = 1;
    for page in 1.. {
        if page > total_pages {
            break;
        }
        let url = Uri::from_str(&format!("https://api.themoviedb.org/3/search/multi?{}", serde_qs::to_string(&json!({
            "query": args.search_text.clone(),
            "page": page,
        })).unwrap())).unwrap();
        let res =
            htreq::get_json::<TmdbSearchRes>(
                &log,
                &mut htreq::connect(&url).await?,
                &url,
                &headers,
                usize::MAX,
            ).await?;
        for res in res.results {
            match res.media_type {
                TmdbSearchResultElementType::Tv => { },
                TmdbSearchResultElementType::Movie => { },
                TmdbSearchResultElementType::Person => {
                    continue;
                },
            }
            search_res.push(res);
        }
        total_pages = res.total_pages;
    }
    for (i, res_el) in search_res.iter().enumerate() {
        println!(
            "{:04}. {} ({}, {})",
            i,
            res_el.name.as_ref().or(res_el.title.as_ref()).unwrap_or(&String::new()),
            res_el.media_type,
            res_el.release_date.as_ref().or(res_el.first_air_date.as_ref()).cloned().unwrap_or_default()
        );
    }
    let search_res = loop {
        let line = match usize::from_str(&ask("Choice").await?) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("Error reading choice: {}", e);
                continue;
            },
        };
        if line >= search_res.len() {
            continue;
        };
        break search_res[line].clone();
    };
    let album_name = search_res.name.or(search_res.title).unwrap_or_default();
    match search_res.media_type {
        TmdbSearchResultElementType::Person => {
            unreachable!();
        },
        TmdbSearchResultElementType::Tv => {
            #[derive(Deserialize)]
            struct TvRes {
                poster_path: String,
                number_of_seasons: usize,
            }

            let lookup_res = {
                let detail_url =
                    Uri::from_str(&format!("https://api.themoviedb.org/3/tv/{}", search_res.id)).unwrap();
                sleep(Duration::from_millis(100)).await;
                htreq::get_json::<TvRes>(
                    &log,
                    &mut htreq::connect(&detail_url).await?,
                    &detail_url,
                    &headers,
                    usize::MAX,
                ).await?
            };
            let mut total_i = 0;
            let mut paths = meta.keys().cloned().collect::<Vec<_>>().into_iter();

            #[derive(Deserialize)]
            struct TvEpisodeRes {
                name: String,
            }

            #[derive(Deserialize)]
            struct TvSeasonRes {
                name: String,
                poster_path: String,
                episodes: Vec<TvEpisodeRes>,
            }

            if let Some(season_i) = args.season {
                let season_res = {
                    let detail_url =
                        Uri::from_str(
                            &format!("https://api.themoviedb.org/3/tv/{}/season/{}", search_res.id, season_i),
                        ).unwrap();
                    sleep(Duration::from_millis(100)).await;
                    htreq::get_json::<TvSeasonRes>(
                        &log,
                        &mut htreq::connect(&detail_url).await?,
                        &detail_url,
                        &headers,
                        usize::MAX,
                    ).await?
                };
                let mut episodes = season_res.episodes.into_iter();
                let album_name = season_res.name;
                for (res, path) in Iterator::zip(&mut episodes, &mut paths) {
                    meta.entry(path).or_default().1 = Some(Track {
                        album_name: Some(album_name.clone()),
                        index: Some((total_i + 1).to_string()),
                        name: Some(res.name),
                        tmdb: Some(mkv_tag_tmdb_tv_id(search_res.id)),
                    });
                    total_i += 1;
                }
                for res in episodes {
                    meta.entry(PathBuf::from(format!("Missing file - e{}", total_i))).or_default().1 = Some(Track {
                        album_name: Some(album_name.clone()),
                        index: Some((total_i + 1).to_string()),
                        name: Some(res.name),
                        tmdb: Some(mkv_tag_tmdb_tv_id(search_res.id)),
                    });
                    total_i += 1;
                }
                tmdb_download_image(&log, &headers, &cwd, &config_res, &season_res.poster_path).await?;
            } else {
                tmdb_download_image(&log, &headers, &cwd, &config_res, &lookup_res.poster_path).await?;
                for season_i in 0 .. lookup_res.number_of_seasons {
                    let season_res = {
                        let detail_url =
                            Uri::from_str(
                                &format!("https://api.themoviedb.org/3/tv/{}/season/{}", search_res.id, season_i + 1),
                            ).unwrap();
                        sleep(Duration::from_millis(100)).await;
                        htreq::get_json::<TvSeasonRes>(
                            &log,
                            &mut htreq::connect(&detail_url).await?,
                            &detail_url,
                            &headers,
                            usize::MAX,
                        ).await?
                    };
                    let mut episodes = season_res.episodes.into_iter();
                    for (res, path) in Iterator::zip(&mut episodes, &mut paths) {
                        meta.entry(path).or_default().1 = Some(Track {
                            album_name: Some(album_name.clone()),
                            index: Some((total_i + 1).to_string()),
                            name: Some(res.name),
                            tmdb: Some(mkv_tag_tmdb_tv_id(search_res.id)),
                        });
                        total_i += 1;
                    }
                    for res in episodes {
                        meta.entry(PathBuf::from(format!("Missing file - e{}", total_i))).or_default().1 =
                            Some(Track {
                                album_name: Some(album_name.clone()),
                                index: Some((total_i + 1).to_string()),
                                name: Some(res.name),
                                tmdb: Some(mkv_tag_tmdb_tv_id(search_res.id)),
                            });
                        total_i += 1;
                    }
                }
            }
            for path in paths {
                meta.entry(path).or_default().1 = Some(Track {
                    album_name: Some(album_name.clone()),
                    index: Some((total_i + 1).to_string()),
                    name: Some(format!("Unknown")),
                    tmdb: Some(mkv_tag_tmdb_tv_id(search_res.id)),
                });
                total_i += 1;
            }
        },
        TmdbSearchResultElementType::Movie => {
            #[derive(Deserialize)]
            struct MovieRes {
                poster_path: String,
            }

            let lookup_res = {
                let detail_url =
                    Uri::from_str(&format!("https://api.themoviedb.org/3/movie/{}", search_res.id)).unwrap();
                sleep(Duration::from_millis(100)).await;
                htreq::get_json::<MovieRes>(
                    &log,
                    &mut htreq::connect(&detail_url).await?,
                    &detail_url,
                    &headers,
                    usize::MAX,
                ).await?
            };
            let paths = meta.keys().cloned().collect::<Vec<_>>().into_iter();
            for (i, path) in paths.enumerate() {
                meta.entry(path).or_default().1 = Some(Track {
                    album_name: Some(album_name.clone()),
                    index: Some((i + 1).to_string()),
                    name: Some(format!("Track {}", i + 1)),
                    tmdb: Some(mkv_tag_tmdb_movie_id(search_res.id)),
                });
            }
            tmdb_download_image(&log, &headers, &cwd, &config_res, &lookup_res.poster_path).await?;
        },
    }
    return Ok(());
}
