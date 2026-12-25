//! Prints what is playing, or sends a command: np [playpause|next|prev] <helper dylib>.

use now_playing::{Command, query, send};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match args.first().map(String::as_str) {
        Some("playpause") => Some(Command::PlayPause),
        Some("next") => Some(Command::Next),
        Some("prev") => Some(Command::Previous),
        _ => None,
    };
    if let Some(command) = command {
        println!("sent: {}", send(command));
        // The command travels asynchronously, so the process must outlive it.
        std::thread::sleep(std::time::Duration::from_millis(300));
        return;
    }
    let Some(helper) = args.first() else {
        println!("pass the path of libnow_playing_helper.dylib to query the track");
        return;
    };
    let started = std::time::Instant::now();
    match query(std::path::Path::new(helper)) {
        Some(np) => println!(
            "title: {}\nartist: {}\nalbum: {}\napp: {:?}\nplaying: {}\nduration: {:?}\nelapsed: {:?}\nartwork bytes: {}",
            np.title,
            np.artist,
            np.album,
            np.app_bundle_id,
            np.is_playing,
            np.duration,
            np.elapsed,
            np.artwork.map_or(0, |a| a.len())
        ),
        None => println!("nothing is playing"),
    }
    println!("query took {:?}", started.elapsed());
}
