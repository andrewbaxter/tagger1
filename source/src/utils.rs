use {
    aargvark::Aargvark,
    async_tempfile::TempFile,
    flowcontrol::exenum,
    loga::{
        ea,
        DebugDisplay,
        ErrContext,
        Log,
        ResultContext,
    },
    serde::{
        de::DeserializeOwned,
        Deserialize,
        Serialize,
    },
    std::{
        collections::{
            BTreeMap,
            BTreeSet,
            HashMap,
        },
        env,
        path::PathBuf,
        str::FromStr,
    },
    tokio::{
        fs::{
            read,
            write,
        },
        process::Command,
    },
};

#[derive(Serialize, Deserialize, Aargvark, Clone, Copy, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ComicLanguage {
    En,
    Ja,
}

impl ToString for ComicLanguage {
    fn to_string(&self) -> String {
        return exenum!(serde_json::to_value(self).unwrap(), serde_json:: Value:: String(v) => v).unwrap();
    }
}

impl FromStr for ComicLanguage {
    type Err = loga::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        return Ok(serde_json::from_value(serde_json::Value::String(s.to_string())).context("Invalid language")?);
    }
}

pub fn env_var(k: &str) -> Result<String, loga::Error> {
    return Ok(env::var(k).context(format!("Error reading environment variable [{}]", k))?);
}

pub async fn ask(prompt: &str) -> Result<String, loga::Error> {
    eprint!("{}: ", prompt);
    let mut out = String::new();
    std::io::stdin().read_line(&mut out).context("Error reading stdin line")?;
    return Ok(out.trim().to_string());
}

pub async fn edit<
    T: Serialize + DeserializeOwned,
>(
    log: &Log,
    editor: &String,
    meta: BTreeMap<PathBuf, (Option<T>, Option<T>)>,
) -> Result<HashMap<PathBuf, T>, loga::Error> {
    // User editing
    let f = TempFile::new().await.context("Error creating temp meta file for editing")?;
    write(f.file_path(), serde_json::to_string_pretty(&meta.into_iter().map(|(p, v)| {
        let mut old = HashMap::new();
        if let Some(old1) = v.0 {
            old =
                exenum!(serde_json::to_value(old1).unwrap(), serde_json:: Value:: Object(m) => m)
                    .unwrap()
                    .into_iter()
                    .collect();
        }
        let mut new = HashMap::new();
        if let Some(new1) = v.1 {
            new =
                exenum!(serde_json::to_value(new1).unwrap(), serde_json:: Value:: Object(m) => m)
                    .unwrap()
                    .into_iter()
                    .collect();
        }
        let mut all_keys = BTreeSet::new();
        all_keys.extend(old.keys().cloned());
        all_keys.extend(new.keys().cloned());
        let mut kv = BTreeMap::new();
        for k in all_keys {
            let out_v;
            let out_v_new;
            match (
                //. .
                old.remove(&k).filter(|v| match v {
                    serde_json::Value::Null => false,
                    _ => true,
                }),
                new.remove(&k).filter(|v| match v {
                    serde_json::Value::Null => false,
                    _ => true,
                }),
            ) {
                (None, None) => {
                    out_v = serde_json::Value::String(format!(""));
                    out_v_new = None;
                },
                (None, Some(v)) => {
                    out_v = v;
                    out_v_new = None;
                },
                (Some(v), None) => {
                    out_v = v;
                    out_v_new = None;
                },
                (Some(old), Some(new)) => {
                    if old != new {
                        out_v_new = Some(new);
                    } else {
                        out_v_new = None;
                    }
                    out_v = old;
                },
            }
            kv.insert(k.clone(), out_v.clone());
            if let Some(v) = out_v_new {
                kv.insert(format!("{}_new", k), v.clone());
            }
        }
        (p, kv)
    }).collect::<BTreeMap<_, _>>()).unwrap())
        .await
        .context_with("Error writing meta for human verification", ea!(path = f.file_path().dbg_str()))?;
    return Ok(loop {
        let mut edit = Command::new(&editor);
        edit.arg(f.file_path());
        let edit_res =
            edit
                .spawn()
                .context_with("Error running editor", ea!(command = edit.dbg_str()))?
                .wait()
                .await
                .context_with("Error running editor", ea!(command = edit.dbg_str()))?;
        if !edit_res.success() {
            return Err(
                loga::err_with("Error editing meta", ea!(command = edit.dbg_str(), status = edit_res.dbg_str())),
            );
        }
        let meta =
            read(&f.file_path())
                .await
                .context_with("Error reading meta back in", ea!(path = f.file_path().dbg_str()))?;
        match serde_json::from_slice::<HashMap<PathBuf, T>>(&meta) {
            Ok(v) => break v,
            Err(e) => {
                log.log_err(
                    loga::WARN,
                    e.context_with(
                        "Error reading meta back in, will retry",
                        ea!(path = f.file_path().dbg_str(), contents = String::from_utf8_lossy(&meta)),
                    ),
                );
                ask("Type [okay]").await?;
            },
        }
    });
}
