//! `jukelet-poc-migration`: reads the PoC's `config.yaml` and writes documents of the layer `files` into a folder.

use jukelet_poc_migration::{Options, REPORT, Spotify, copy_pictures, migrate, write};
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
Usage: jukelet-poc-migration <config.yaml> --out <folder> --sonos <device> [options]

Reads the configuration of the proof of concept and writes documents of Jukelet's layer `files` into <folder>,
with a report and a file of what could not be carried over yet. The PoC's file is only read.

  --out <folder>          Where the files are written; the folder is made if it is not there.
  --sonos <device>        The speaker the PoC plays on (its SONOS_SPEAKER), as the Sonos plugin names it: the
                          room as a word, 'pokoj-mii' for 'Pokój Mii'.
  --sonos-host <address>  A speaker that a search does not find (the PoC's SONOS_IP). May be given again.
  --media <folder>        The folder of the local files (the PoC's SONOS_MEDIA_DIR), as the node will see it.
  --max-volume <percent>  The highest volume of the volume keys (STREAMBOX_MAX_VOLUME; 70 without it).
  --volume-step <points>  The step of a volume key (STREAMBOX_VOLUME_STEP; 10 without it).
  --story-limit <number>  The daily limit of the PoC's settings page, 0 to 50. Without it no limit is written.
  --story-grace <seconds> How long a story plays before it counts, 0 to 600 (60 without it).
  --story-say <words>     What a press hears once the limit is reached, in the household's language; the PoC
                          plays a recording of it. Needs --language.
  --story-recording <file>  That recording (the PoC's STREAMBOX_STORY_LIMIT_MESSAGE), as a path below <folder>.
  --profile <key>         The key of the one profile (family without it).
  --profile-name <name>   Its name (Family without it).
  --language <tag>        The household's language, as pl.
  --timezone <name>       The household's time zone, as Europe/Warsaw.
  --pictures-from <folder>  The PoC's folder: the pictures its configuration names are copied from it into
                          <folder>, under the same paths. Without it they are named and not copied.
  --spotify <where>       pending (without it): items of Spotify go to the file of pending elements, and a
                          node applies the documents. write: they go into the documents with a source
                          `spotify`, which a node starts once its `client-id` and `accounts` are added; the
                          report says how.
  --spotify-device <name> The Spotify Connect device the PoC plays on when no speaker is set (its
                          SPOTIFY_PREFERRED_DEVICE, or the name of its machine without it). It is written as a
                          commented output `spotify-connect`, which the household confirms and takes the `#` from.
  --force                 Replace files of an earlier run.
";

/// What the command line says: the PoC's file, the folder to write into, the PoC's folder to copy pictures from,
/// the options of the migration, and whether files may be replaced.
type Arguments = (PathBuf, PathBuf, Option<PathBuf>, Options, bool);

fn arguments() -> Result<Arguments, String> {
    let mut arguments = std::env::args().skip(1);
    let (mut input, mut out, mut pictures, mut force) = (None, None, None, false);
    let mut options = Options::new("");
    while let Some(argument) = arguments.next() {
        // A value is not an option: `--out --force` names no folder.
        let mut value = || match arguments.next() {
            Some(value) if value.starts_with("--") => Err(format!(
                "{argument} needs a value, and '{value}' is an option"
            )),
            Some(value) => Ok(value),
            None => Err(format!("{argument} needs a value")),
        };
        let number = |text: String| {
            text.parse::<i64>()
                .map_err(|_| format!("'{text}' is not a whole number"))
        };
        match argument.as_str() {
            "--out" => out = Some(PathBuf::from(value()?)),
            "--pictures-from" => pictures = Some(PathBuf::from(value()?)),
            "--sonos" => options.sonos = value()?,
            "--sonos-host" => options.sonos_hosts.push(value()?),
            "--media" => options.media = Some(value()?),
            "--max-volume" => options.max_volume = number(value()?)?,
            "--volume-step" => options.volume_step = number(value()?)?,
            "--story-limit" => options.story_limit = Some(number(value()?)?),
            "--story-grace" => options.story_grace = Some(number(value()?)?),
            "--story-say" => options.story_say = Some(value()?),
            "--story-recording" => options.story_recording = Some(value()?),
            "--profile" => options.profile = value()?,
            "--profile-name" => options.profile_name = value()?,
            "--language" => options.language = Some(value()?),
            "--timezone" => options.timezone = Some(value()?),
            "--spotify" => {
                options.spotify = match value()?.as_str() {
                    "pending" => Spotify::Pending,
                    "write" => Spotify::Write,
                    other => return Err(format!("--spotify is pending or write, not '{other}'")),
                }
            }
            "--spotify-device" => options.spotify_device = Some(value()?),
            "--force" => force = true,
            option if option.starts_with("--") => {
                return Err(format!("there is no option '{option}'"));
            }
            _ if input.is_none() => input = Some(PathBuf::from(&argument)),
            _ => {
                return Err(format!(
                    "one configuration is read, and '{argument}' is a second"
                ));
            }
        }
    }
    let input = input.ok_or("name the PoC's config.yaml")?;
    let out = out.ok_or("name the folder to write into with --out")?;
    if options.sonos.is_empty() {
        return Err(
            "name the speaker with --sonos: the migration writes the Sonos output. The PoC's other output, a \
             Spotify Connect device, is written as a commented output `spotify-connect` (--spotify-device), which \
             the household confirms"
                .to_owned(),
        );
    }
    Ok((input, out, pictures, options, force))
}

fn main() -> ExitCode {
    if std::env::args().any(|argument| argument == "--help" || argument == "-h") {
        print!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let (input, out, pictures, options, force) = match arguments() {
        Ok(arguments) => arguments,
        Err(reason) => {
            eprint!("jukelet-poc-migration: {reason}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let made = std::fs::read_to_string(&input)
        .map_err(|error| error.to_string())
        .and_then(|text| migrate(&text, &options));
    let migration = match made {
        Ok(migration) => migration,
        Err(reason) => {
            eprintln!("jukelet-poc-migration: {}: {reason}", input.display());
            return ExitCode::FAILURE;
        }
    };
    if let Err(reason) = write(&migration, &out, force) {
        eprintln!("jukelet-poc-migration: {reason}");
        return ExitCode::FAILURE;
    }
    let kept = match pictures.map(|poc| copy_pictures(&migration, &poc, &out, force)) {
        Some(Err(reason)) => {
            eprintln!("jukelet-poc-migration: {reason}");
            return ExitCode::FAILURE;
        }
        Some(Ok(kept)) => kept,
        None => Vec::new(),
    };
    let report = (migration.files.iter()).find(|(name, _)| *name == REPORT);
    print!(
        "{}",
        report.map(|(_, text)| text.as_str()).unwrap_or_default()
    );
    println!("\nWritten into {}:", out.display());
    for (name, _) in &migration.files {
        println!("  {name}");
    }
    for line in kept {
        eprintln!("jukelet-poc-migration: {line}");
    }
    ExitCode::SUCCESS
}
