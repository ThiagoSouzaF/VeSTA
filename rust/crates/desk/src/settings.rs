use vesta_contract::{
    Event,
    event::Domain,
    settings::{GetSettings, SaveSettings, Settings, Theme},
};
use vesta_hub::Hub;
use vesta_store::Store;

const KEY: &str = "settings";

pub fn mount(hub: &Hub, store: &Store) {
    let s = store.clone();
    hub.serve(move |_: GetSettings| {
        let store = s.clone();
        async move { Ok(tidy(store.record(KEY)?.unwrap_or_default())) }
    });
    let (s, h) = (store.clone(), hub.clone());
    hub.serve(move |SaveSettings(settings)| {
        let (store, hub) = (s.clone(), h.clone());
        async move {
            let settings = tidy(settings);
            store.save_record(KEY, &settings)?;
            hub.emit(Event::Changed(Domain::Settings));
            Ok(settings)
        }
    });
}

fn tidy(mut settings: Settings) -> Settings {
    if settings.theme == Theme::Old {
        settings.theme = Theme::Ink;
    }
    // De 80% a 160%, em passos de 10%.
    settings.font_scale = ((settings.font_scale * 10.0).round() / 10.0).clamp(0.8, 1.6);
    settings.chat_scale = Settings::tidy_chat_scale(settings.chat_scale);
    settings.follow_minutes = settings.follow_minutes.clamp(5, 24 * 60);
    settings.follow_max = settings.follow_max.clamp(1, 10);
    settings
}
