fn main() -> anyhow::Result<()> {
    use jimao_core::sim::snapshot::{GameSnapshot, traced_snapshot_layout};

    let mut args = std::env::args_os().skip(1);
    match (args.next(), args.next()) {
        (None, None) => println!("{}", traced_snapshot_layout()),
        (Some(arg), None) if arg == "--describe" => {
            let layout = jimao_core::util::save_codec::layout::describe::<GameSnapshot>()?;
            print!("{layout}");
        }
        _ => anyhow::bail!("Usage: snapshot-layout [--describe]"),
    }
    Ok(())
}
