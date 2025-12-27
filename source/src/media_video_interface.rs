use {
    serde::{
        Deserialize,
        Serialize,
    },
};

#[derive(Deserialize, Serialize)]
pub struct Track {
    pub album_name: Option<String>,
    pub index: Option<String>,
    pub name: Option<String>,
    pub tmdb: Option<String>,
}
