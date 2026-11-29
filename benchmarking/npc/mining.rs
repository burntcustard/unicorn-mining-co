use std::error::Error;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::sync::Arc;

use unicorn_mining_server::game_session::authoritative::MiningCase;
use unicorn_mining_server::runtime::parse_world_seed;
use unicorn_mining_server::specs::Catalog;

fn write_record(out: &mut impl Write, kind: u8, tick: u64, payload: &[u8]) -> io::Result<()> {
    let length = u32::try_from(payload.len()).map_err(io::Error::other)?;
    out.write_all(&[kind])?;
    out.write_all(&tick.to_le_bytes())?;
    out.write_all(&length.to_le_bytes())?;
    out.write_all(payload)?;
    out.flush()
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let mut seed = None;
    let mut seconds = 3600u32;
    let mut output = None;
    let mut trace = false;
    let mut capture = false;
    let mut stop_on_repair = false;
    let mut samples_per_second = 1u32;
    let mut watch_stream = false;
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .ok_or_else(|| format!("missing value for {arg}"))
        };
        match arg.as_str() {
            "--output" => output = Some(PathBuf::from(value()?)),
            "--seed" => seed = Some(value()?.parse::<u32>()?),
            "--seconds" => seconds = value()?.parse()?,
            "--natural" => {} // Older commands explicitly requested the procedural field.
            "--trace" => trace = true,
            "--stop-on-repair" => stop_on_repair = true,
            "--samples-per-second" => samples_per_second = value()?.parse()?,
            "--capture-stream" => {
                capture = true;
                watch_stream = true;
            }
            "--watch-stream" => watch_stream = true,
            _ => return Err(format!("unknown option {arg}").into()),
        }
    }
    if seconds == 0 {
        return Err("use positive --seconds".into());
    }
    if !(1..=30).contains(&samples_per_second) {
        return Err("use --samples-per-second between 1 and 30".into());
    }
    let seed = match seed {
        Some(seed) => seed,
        None => parse_world_seed(std::env::var_os("WORLD_SEED").as_deref())? as u32,
    };
    let mut file = if let Some(path) = output {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)?;
        }
        Some(File::create(path)?)
    } else {
        None
    };
    let catalog = Arc::new(Catalog::load()?);
    let mut stream = watch_stream.then(|| BufWriter::new(io::stdout().lock()));
    let case = MiningCase {
        seed,
        duration: seconds,
        capture,
        trace,
        stop_on_repair,
        samples_per_second,
    };
    let scenario = "mining";
    let mut elapsed = 0;
    let result = if let Some(out) = &mut stream {
        let start = serde_json::json!({
            "seed": seed,
            "scenario": scenario,
            "natural": true,
            "stepSeconds": catalog.simulation.simulation_step,
        });
        write_record(out, 0, 0, &serde_json::to_vec(&start)?)?;
        case.run(
            Arc::clone(&catalog),
            Some(&mut |kind, tick, packet| {
                elapsed = tick;
                write_record(out, kind, tick, packet)
            }),
        )
    } else {
        case.run(Arc::clone(&catalog), None)
    };
    let (report, success) = match result {
        Ok(result) => result,
        Err(error) => (
            serde_json::json!({
                "seed": seed,
                "scenario": scenario,
                "natural": true,
                "error": error.to_string(),
                "passed": false,
            }),
            false,
        ),
    };
    if let Some(out) = &mut stream {
        write_record(out, 2, elapsed, &serde_json::to_vec(&report)?)?;
    } else {
        println!("{report}");
    }
    if let Some(file) = &mut file {
        writeln!(file, "{report}")?;
    }
    if !success {
        return Err("miner benchmark missed a gameplay target".into());
    }
    Ok(())
}
