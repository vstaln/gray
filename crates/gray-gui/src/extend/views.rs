use crate::app::{Act, Tab};
use crate::art::icons::GIcon;
use crate::extend::leaves::SEARCH;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    Sidebar,
    Home,
    Pane,
}

pub struct View {
    pub id: &'static str,
    pub title: &'static str,
    pub icon: GIcon,
    places: &'static [Place],
}

const fn view(
    id: &'static str,
    title: &'static str,
    icon: GIcon,
    places: &'static [Place],
) -> View {
    View {
        id,
        title,
        icon,
        places,
    }
}

pub const VIEWS: [View; 9] = [
    view("main", "General", GIcon::Message, &[Place::Sidebar]),
    view(
        "inbox",
        "Activity",
        GIcon::Inbox,
        &[Place::Sidebar, Place::Home],
    ),
    view(
        "new",
        "New chat",
        GIcon::Plus,
        &[Place::Sidebar, Place::Home],
    ),
    view("search", "Search", GIcon::Search, &[Place::Sidebar]),
    view("plugins", "Plugins", GIcon::Plug, &[Place::Sidebar]),
    view("changes", "Changes", GIcon::Columns, &[Place::Pane]),
    view("live", "Live", GIcon::Eye, &[Place::Pane]),
    view("browser", "Browser", GIcon::Globe, &[Place::Pane]),
    view("widget", "Plugin widget", GIcon::Chart, &[Place::Pane]),
];

pub fn at(place: Place) -> impl Iterator<Item = &'static View> {
    VIEWS.iter().filter(move |v| v.places.contains(&place))
}

pub fn find(id: &str, place: Place) -> Option<&'static View> {
    at(place).find(|v| v.id == id)
}

impl View {
    pub fn open(&self) -> Act {
        match self.id {
            "inbox" => Act::Home,
            "main" => Act::Main,
            "new" => Act::New,
            "search" => Act::Page(SEARCH.into()),
            "plugins" => Act::Tab(Tab::Plugins),
            id => Act::Pane(id),
        }
    }
}
