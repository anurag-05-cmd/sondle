// Only used by the explicit studio-snapshots command. The host provides
// bounded thumbnails. No network calls or reads of the listener's library.
use super::{Collection, ModelRc, Studio, Track, VecModel, clock, live_art};

pub(super) fn capture(ui: &Studio, save: &impl Fn(&str) -> crate::Result<()>) -> crate::Result<()> {
    let mut songs = Vec::new();
    for (i, (title, artist, album, seconds)) in [
        ("After Hours", "The Weeknd", "The Highlights", 352),
        ("Nights", "Frank Ocean", "Blonde", 307),
        ("Midnight City", "M83", "Hurry Up, We're Dreaming", 244),
        ("Instant Crush", "Daft Punk", "Random Access Memories", 337),
        ("505", "Arctic Monkeys", "Favourite Worst Nightmare", 253),
        ("Space Song", "Beach House", "Depression Cherry", 320),
        ("The Less I Know the Better", "Tame Impala", "Currents", 216),
    ]
    .into_iter()
    .enumerate()
    {
        let file = format!("review-art/{i}.png");
        let rgba = std::fs::metadata(&file)
            .ok()
            .filter(|m| m.len() < 512 * 1024)
            .and_then(|_| std::fs::read(file).ok())
            .and_then(|bytes| live_art::decode(bytes, 256));
        let cover = rgba.as_ref().map(|bytes| {
            slint::Image::from_rgba8(
                slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(bytes, 256, 256),
            )
        });
        songs.push(Track {
            id: i as i32,
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            seconds,
            duration: clock(seconds as u64 * 1000),
            has_cover: cover.is_some(),
            cover: cover.unwrap_or_default(),
            ..Track::default()
        });
    }
    let collection = |i: usize, title: &str, subtitle: &str| Collection {
        id: i as i32,
        title: title.into(),
        subtitle: subtitle.into(),
        cover: songs[i].cover.clone(),
        has_cover: songs[i].has_cover,
        ..Collection::default()
    };
    let lists = ModelRc::new(VecModel::from(vec![
        collection(2, "Late night", "7 tracks"),
        collection(6, "On repeat", "4 tracks"),
    ]));
    let rows = |ids: &[usize]| {
        ModelRc::new(VecModel::from(
            ids.iter().map(|&i| songs[i].clone()).collect::<Vec<_>>(),
        ))
    };
    ui.set_starter(ModelRc::default());
    ui.set_current(songs[0].clone());
    ui.set_playing(true);
    ui.set_status("Playing".into());
    ui.set_elapsed("1:49".into());
    ui.set_position(109.0 / 352.0);
    ui.set_shortcuts(lists.clone());
    ui.set_shelf(lists.clone());
    ui.set_picks(rows(&[0, 2, 3, 1, 4, 5]));
    ui.set_album_picks(rows(&[5, 4, 6]));
    ui.set_artist_picks(rows(&[1, 3, 4]));
    ui.set_drawer_songs(rows(&[1, 2, 3]));
    ui.set_queue_count(3);
    ui.set_next_song(songs[1].clone());
    ui.set_page(0);
    save("Browse.png")?;
    ui.set_theme_mode(1);
    save("Paper.png")?;
    ui.set_theme_mode(0);
    ui.set_page(5);
    ui.set_heading("Albums".into());
    ui.set_description("".into());
    ui.set_collections(ModelRc::new(VecModel::from(
        songs
            .iter()
            .enumerate()
            .map(|(i, t)| collection(i, &t.album, &t.artist))
            .collect::<Vec<_>>(),
    )));
    save("Albums.png")?;
    ui.set_page(6);
    ui.set_heading("Playlists".into());
    ui.set_collections(lists);
    save("Lists.png")?;
    ui.set_page(1);
    ui.set_heading("Search".into());
    ui.set_top_result(songs[2].clone());
    ui.set_songs(rows(&[2]));
    ui.set_song_total(1);
    ui.set_list_title("Songs".into());
    ui.set_query("Midnight City".into());
    save("Search.png")?;
    ui.set_query("".into());
    ui.set_songs(rows(&[0, 1, 2, 3, 4, 5, 6]));
    ui.set_song_total(7);
    ui.set_page(4);
    ui.set_heading("Liked songs".into());
    ui.set_like_count(7);
    ui.set_detail_minutes(34);
    save("Favourites.png")?;
    ui.set_page(7);
    ui.set_heading("Late night".into());
    ui.set_detail_art(songs[2].clone());
    ui.set_detail_count(7);
    ui.set_playlist_detail(true);
    save("Collection.png")?;
    ui.set_drawer(true);
    save("Lineup.png")?;
    ui.set_drawer(false);
    ui.set_audio_tab(true);
    save("Output.png")?;
    ui.set_audio_tab(false);
    ui.set_deck_pinned(false);
    save("Collapsed.png")?;
    ui.set_deck_pinned(true);
    ui.set_page(11);
    save("Listening.png")?;
    Ok(())
}
