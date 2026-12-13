fn frame(game: &mut Game<'_>) {
    let local = game.title.is_none() && (game.remote.is_none() || game.integrated.is_some());
    let connected = game.title.is_none() && game.remote.is_some() && game.integrated.is_none();
    match tailcat_for_horizon::native_frame(local, connected, game.title.is_some()) {
        tailcat_for_horizon::NativeAction::Share => {
            let result = if let Some(port) = game.lan_port() {
                Ok(port)
            } else {
                game.lan_control(&["lan", "open", "force"])
                    .map_err(|error| error.to_string())
                    .and_then(|_| {
                        game.lan_port()
                            .ok_or_else(|| "World was not published".to_owned())
                    })
            };
            tailcat_for_horizon::native_share_result(result);
        }
        tailcat_for_horizon::NativeAction::Connect(address) => {
            let result = game
                .connect_server(&address, "Tailcat")
                .map_err(|error| error.to_string());
            tailcat_for_horizon::native_connect_result(result);
        }
        tailcat_for_horizon::NativeAction::None => {}
    }
}
