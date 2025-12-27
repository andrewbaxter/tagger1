use {
    crate::{
        media_comic_interface::Track,
        utils::{
            ask,
            ComicLanguage,
        },
    },
    aargvark::Aargvark,
    http::Uri,
    htwrap::htreq,
    loga::{
        ErrContext,
        Log,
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
    tokio::time::sleep,
};

#[derive(Aargvark)]
pub struct SourceMangaupdates {
    search_text: String,
    allow_adult: Option<()>,
    allow_hentai: Option<()>,
    allow_doujin: Option<()>,
}

pub async fn do_mangaupdates(
    log: &Log,
    args: SourceMangaupdates,
    language: Option<ComicLanguage>,
    meta: &mut BTreeMap<PathBuf, (Option<Track>, Option<Track>)>,
) -> Result<(), loga::Error> {
    let headers =
        [
            ("Content-Type".to_string(), "application/json".to_string()),
            ("Accept".to_string(), "application/json".to_string()),
        ]
            .into_iter()
            .collect::<HashMap<_, _>>();

    #[derive(Deserialize, Clone)]
    struct MangaUpdatesSearchResultElement1 {
        series_id: usize,
        title: String,
    }

    #[derive(Deserialize, Clone)]
    struct MangaUpdatesSearchResultElement {
        record: MangaUpdatesSearchResultElement1,
    }

    #[derive(Deserialize)]
    struct MangaUpdatesSearchRes {
        results: Vec<MangaUpdatesSearchResultElement>,
        //. total_hits: usize,
    }

    let url = Uri::from_str(&"https://api.mangaupdates.com/v1/series/search").unwrap();
    let mut exclude = vec![];
    if !args.allow_adult.is_some() {
        exclude.push("Adult");
    }
    if !args.allow_doujin.is_some() {
        exclude.push("Doujinshi");
    }
    if !args.allow_hentai.is_some() {
        exclude.push("Hentai");
    }
    let res =
        htreq::post_json::<MangaUpdatesSearchRes>(&log, &mut htreq::connect(&url).await?, &url, &headers, json!({
            "search": args.search_text.clone(),
            "page": 1,
            "exclude_genre": exclude,
        }), usize::MAX).await?;
    let mut search_res = vec![];
    for res in res.results {
        search_res.push(res.record);
    }
    for (i, res_el) in search_res.iter().enumerate() {
        println!("{:04}. {}", i, res_el.title);
    }
    let search_res = loop {
        let line = match usize::from_str(&ask("Choice").await?) {
            Ok(l) => l,
            Err(e) => {
                log.log_err(loga::WARN, e.context("Error reading choice"));
                continue;
            },
        };
        if line >= search_res.len() {
            continue;
        };
        break search_res[line].clone();
    };

    #[derive(Deserialize)]
    struct MangaResAssociated {
        title: String,
    }

    #[derive(Deserialize)]
    struct MangaResAuthor {
        name: String,
        r#type: String,
    }

    #[derive(Deserialize)]
    struct MangaRes {
        authors: Vec<MangaResAuthor>,
        associated: Vec<MangaResAssociated>,
    }

    let lookup_res = {
        let detail_url =
            Uri::from_str(&format!("https://api.mangaupdates.com/v1/series/{}", search_res.series_id)).unwrap();
        sleep(Duration::from_millis(100)).await;
        htreq::get_json::<MangaRes>(
            &log,
            &mut htreq::connect(&detail_url).await?,
            &detail_url,
            &headers,
            usize::MAX,
        ).await?
    };
    let lang_detector =
        lingua::LanguageDetectorBuilder::from_languages(
            &vec![lingua::Language::English, lingua::Language::Japanese, lingua::Language::Chinese],
        ).build();
    let mut album_names = HashMap::<lingua::Language, Vec<String>>::new();
    album_names.entry(lingua::Language::English).or_default().push(search_res.title.clone());
    for a in lookup_res.associated {
        album_names
            .entry(lang_detector.detect_language_of(&a.title).unwrap_or(lingua::Language::English))
            .or_default()
            .push(a.title);
    }
    let album_name = language.and_then(|l| album_names.get(&match l {
        ComicLanguage::En => lingua::Language::English,
        ComicLanguage::Ja => lingua::Language::Japanese,
    })).and_then(|t| t.first()).unwrap_or(&search_res.title);
    let author = lookup_res.authors.into_iter().filter(|x| x.r#type == "Author").map(|x| x.name).next().unwrap();
    let paths = meta.keys().cloned().collect::<Vec<_>>().into_iter();
    for (i, path) in paths.enumerate() {
        meta.get_mut(&path).unwrap().1 = Some(Track {
            album_name: Some(album_name.clone()),
            author_name: Some(author.clone()),
            id_mangaupdates: Some(search_res.series_id.to_string()),
            index: Some((i + 1).to_string()),
            rtl: Some(true),
        });
    }
    return Ok(());
}
