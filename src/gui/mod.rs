//! Interface : la fenêtre libcosmic, simple client du daemon.

mod instance;
mod link;
mod theme;
mod window;

/// Point d'entrée de `easypeasyeffects` / `easypeasyeffects gui` : ramène la
/// fenêtre si elle est déjà ouverte, sinon l'ouvre (et démarre le daemon).
pub fn launch(spawn: bool) -> i32 {
    if instance::tell_gui(instance::Order::Show) {
        return 0;
    }
    let Some(listener) = instance::claim("gui") else {
        // Une autre fenêtre vient de s'ouvrir entre-temps.
        instance::tell_gui(instance::Order::Show);
        return 0;
    };
    window::listen_orders(listener);
    window::run(spawn)
}
