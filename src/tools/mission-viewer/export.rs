use std::{env, io, path::PathBuf};

use unicorn_mining_server::game_session::authoritative::AuthoritativeSession;
use unicorn_mining_server::specs::Catalog;

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let database = PathBuf::from(env::args_os().nth(1).ok_or("Missing world database")?);
    let live = serde_json::from_reader(io::stdin().lock())?;
    let snapshot = AuthoritativeSession::export_missions(&database, live, Catalog::load()?.into())?;
    serde_json::to_writer(io::stdout().lock(), &snapshot)?;
    Ok(())
}
