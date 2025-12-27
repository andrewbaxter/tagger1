use {
    serde::{
        Deserialize,
        Serialize,
    },
};

#[derive(Deserialize, Serialize)]
pub struct Track {
    pub album_name: Option<String>,
    pub author_name: Option<String>,
    pub index: Option<String>,
    pub id_mangaupdates: Option<String>,
    pub rtl: Option<bool>,
}
