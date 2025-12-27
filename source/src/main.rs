mod source_tmdb;
mod media_video;
mod utils;
mod source_mangaupdates;
mod media_comic;
mod media_comic_interface;
mod media_video_interface;

use {
    crate::{
        media_comic::{
            do_comic,
            MediaComicArgs,
        },
        media_video::{
            do_video,
            MediaVideoArgs,
        },
        utils::{
            env_var,
        },
    },
    aargvark::{
        vark,
        Aargvark,
    },
    flowcontrol::ta_return,
    std::env::current_dir,
};

#[derive(Aargvark)]
enum Media {
    Comic(MediaComicArgs),
    Video(MediaVideoArgs),
}

#[derive(Aargvark)]
struct Args {
    media: Media,
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    match async {
        ta_return!((), loga::Error);
        let args = vark::<Args>();
        let log = loga::Log::new_root(loga::INFO);
        let editor = env_var("EDITOR")?;
        let cwd = current_dir()?;
        match args.media {
            Media::Comic(media) => {
                do_comic(&log, &editor, &cwd, media).await?;
            },
            Media::Video(media) => {
                do_video(&log, &editor, &cwd, media).await?;
            },
        }
        return Ok(());
    }.await {
        Ok(_) => { },
        Err(e) => {
            loga::fatal(e);
        },
    }
}
