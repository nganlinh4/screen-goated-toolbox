pub(super) fn perform_update(
    staged: &crate::updater::StagedUpdate,
    prepared: super::exit_preparation::ExitPreparation,
) -> anyhow::Result<()> {
    let mut reservation = None;
    staged.with_verified_path_beside(&std::env::current_exe()?, |path| {
        let mut command =
            crate::runtime_support::restart_command(path, std::iter::empty::<&str>())?;
        let (_child, guard) = super::exit_requests::reserve_explicit_exit(|| command.spawn())?;
        reservation = Some(guard);
        Ok(())
    })?;
    let _reservation = reservation;
    super::exit_prepared(prepared)
}
