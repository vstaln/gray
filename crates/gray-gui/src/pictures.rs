use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::*;

use crate::hexart;
use crate::wallpaper::shelve;

const LARGEST_FILE: u64 = 32 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq)]
pub enum House {
    Met,
    National,
    Rijks,
    Nasa,
}

impl House {
    pub const ALL: [House; 4] = [House::Nasa, House::Met, House::National, House::Rijks];

    pub fn title(self) -> &'static str {
        match self {
            House::Met => "The Metropolitan Museum of Art",
            House::National => "National Gallery of Art",
            House::Rijks => "Rijksmuseum",
            House::Nasa => "NASA",
        }
    }
}

pub struct Picture {
    pub house: House,
    pub id: &'static str,
    pub title: &'static str,
    pub by: &'static str,
    pub year: &'static str,
    pub position: &'static str,
    url: &'static str,
    small: &'static [u8],
}

macro_rules! picture {
    ($house:ident, $id:literal, $title:literal, $by:literal, $year:literal, $position:literal, $url:literal) => {
        Picture {
            house: House::$house,
            id: $id,
            title: $title,
            by: $by,
            year: $year,
            position: $position,
            url: $url,
            small: include_bytes!(concat!("../assets/walls/", $id, ".webp")),
        }
    };
}

pub static PICTURES: [Picture; 55] = [
    picture!(
        Met,
        "landers-peak",
        "Lander's Peak",
        "Albert Bierstadt",
        "1863",
        "center",
        "https://images.metmuseum.org/CRDImages/ad/original/DT82.jpg"
    ),
    picture!(
        Met,
        "heart-of-the-andes",
        "Heart of the Andes",
        "Frederic Edwin Church",
        "1859",
        "center",
        "https://images.metmuseum.org/CRDImages/ad/original/DT78.jpg"
    ),
    picture!(
        Met,
        "the-oxbow",
        "The Oxbow",
        "Thomas Cole",
        "1836",
        "center",
        "https://images.metmuseum.org/CRDImages/ad/original/DP-12550-001.jpg"
    ),
    picture!(
        Met,
        "washington-crossing-the-delaware",
        "Washington Crossing the Delaware",
        "Emanuel Leutze",
        "1851",
        "center",
        "https://images.metmuseum.org/CRDImages/ad/original/DP215410.jpg"
    ),
    picture!(
        Met,
        "the-great-wave",
        "The Great Wave",
        "Katsushika Hokusai",
        "c. 1830–32",
        "center",
        "https://images.metmuseum.org/CRDImages/as/original/DP141042.jpg"
    ),
    picture!(
        Met,
        "northeaster",
        "Northeaster",
        "Winslow Homer",
        "1895",
        "center",
        "https://images.metmuseum.org/CRDImages/ad/original/DT1545.jpg"
    ),
    picture!(
        Met,
        "the-parthenon",
        "The Parthenon",
        "Frederic Edwin Church",
        "1871",
        "center",
        "https://images.metmuseum.org/CRDImages/ad/original/DT1540.jpg"
    ),
    picture!(
        Met,
        "merced-river-yosemite",
        "Merced River, Yosemite",
        "Albert Bierstadt",
        "1866",
        "center",
        "https://images.metmuseum.org/CRDImages/ad/original/DT2961.jpg"
    ),
    picture!(
        Met,
        "an-eruption-of-vesuvius",
        "An Eruption of Vesuvius",
        "Johan Christian Dahl",
        "1824",
        "center",
        "https://images.metmuseum.org/CRDImages/ep/original/DP155336.jpg"
    ),
    picture!(
        Met,
        "the-aegean-sea",
        "The Aegean Sea",
        "Frederic Edwin Church",
        "c. 1877",
        "center",
        "https://images.metmuseum.org/CRDImages/ad/original/ap02.23.jpg"
    ),
    picture!(
        Met,
        "eatons-neck-long-island",
        "Eaton's Neck, Long Island",
        "John Frederick Kensett",
        "1872",
        "center",
        "https://images.metmuseum.org/CRDImages/ad/original/ap74.29.jpg"
    ),
    picture!(
        Met,
        "the-harvesters",
        "The Harvesters",
        "Pieter Bruegel the Elder",
        "1565",
        "center",
        "https://images.metmuseum.org/CRDImages/ep/original/DP119115.jpg"
    ),
    picture!(
        National,
        "autumn-on-the-hudson-river",
        "Autumn on the Hudson River",
        "Jasper Francis Cropsey",
        "1860",
        "center",
        "https://api.nga.gov/iiif/0253c293-4cc1-4131-89a9-f2c997aebba0/full/!2560,2560/0/default.jpg"
    ),
    picture!(
        National,
        "the-much-resounding-sea",
        "The Much Resounding Sea",
        "Thomas Moran",
        "1884",
        "center",
        "https://api.nga.gov/iiif/05213163-b2fc-4523-b963-575f85884783/full/!2560,2560/0/default.jpg"
    ),
    picture!(
        National,
        "the-japanese-footbridge",
        "The Japanese Footbridge",
        "Claude Monet",
        "1899",
        "center",
        "https://api.nga.gov/iiif/0b9cefb5-1ee4-401a-8154-8d4039191a28/full/!2560,2560/0/default.jpg"
    ),
    picture!(
        National,
        "orchid-and-three-hummingbirds",
        "Orchid and Three Hummingbirds",
        "Martin Johnson Heade",
        "1871",
        "center",
        "https://api.nga.gov/iiif/0dde1c3c-6c08-431d-85e2-7288c2c93f26/full/!2560,2560/0/default.jpg"
    ),
    picture!(
        National,
        "the-voyage-of-life-youth",
        "The Voyage of Life: Youth",
        "Thomas Cole",
        "1842",
        "center",
        "https://api.nga.gov/iiif/1c3a0c23-3926-4475-b9b8-59cb1d72b410/full/!2560,2560/0/default.jpg"
    ),
    picture!(
        National,
        "the-voyage-of-life-manhood",
        "The Voyage of Life: Manhood",
        "Thomas Cole",
        "1842",
        "center",
        "https://api.nga.gov/iiif/242acea8-e32b-4119-bd4c-2d8d87675f4b/full/!2560,2560/0/default.jpg"
    ),
    picture!(
        National,
        "moonlight",
        "Moonlight",
        "Claude-Joseph Vernet",
        "1772",
        "center",
        "https://api.nga.gov/iiif/372938c9-5631-4591-a485-fafef0780bb7/full/!2560,2560/0/default.jpg"
    ),
    picture!(
        National,
        "breezing-up",
        "Breezing Up",
        "Winslow Homer",
        "1873-1876",
        "center",
        "https://api.nga.gov/iiif/406b5d56-d196-4bb0-b2e0-5a2f6fd52d0a/full/!2560,2560/0/default.jpg"
    ),
    picture!(
        National,
        "northern-landscape-spring",
        "Northern Landscape, Spring",
        "Caspar David Friedrich",
        "c. 1825",
        "center",
        "https://api.nga.gov/iiif/40bb6453-0326-4377-8ffd-872226a0e5d8/full/!2560,2560/0/default.jpg"
    ),
    picture!(
        National,
        "niagara",
        "Niagara",
        "Frederic Edwin Church",
        "1857",
        "center",
        "https://api.nga.gov/iiif/4d6a4fa1-db74-4586-a753-9951bc5945a3/full/!2560,2560/0/default.jpg"
    ),
    picture!(
        National,
        "the-voyage-of-life-old-age",
        "The Voyage of Life: Old Age",
        "Thomas Cole",
        "1842",
        "center",
        "https://api.nga.gov/iiif/4db3a919-839b-4813-b159-09bab60be497/full/!2560,2560/0/default.jpg"
    ),
    picture!(
        National,
        "approach-to-venice",
        "Approach to Venice",
        "J. M. W. Turner",
        "1844",
        "center",
        "https://api.nga.gov/iiif/4f117b4f-4efe-4b2e-88e7-a01975003d95/full/!2560,2560/0/default.jpg"
    ),
    picture!(
        National,
        "lake-lucerne",
        "Lake Lucerne",
        "Albert Bierstadt",
        "1858",
        "center",
        "https://api.nga.gov/iiif/5f1692b3-d8ed-4a65-a4f5-281387550c8d/full/!2560,2560/0/default.jpg"
    ),
    picture!(
        National,
        "buffalo-trail",
        "Buffalo Trail",
        "Albert Bierstadt",
        "1869",
        "center",
        "https://api.nga.gov/iiif/8681fef5-68c8-4449-9a71-4722f0bc2899/full/!2560,2560/0/default.jpg"
    ),
    picture!(
        National,
        "tropical-forest-with-monkeys",
        "Tropical Forest with Monkeys",
        "Henri Rousseau",
        "1910",
        "center",
        "https://api.nga.gov/iiif/95f1ff73-c4e9-45d4-ae3a-79837c4926d8/full/!2560,2560/0/default.jpg"
    ),
    picture!(
        National,
        "el-rio-de-luz",
        "El Rio de Luz",
        "Frederic Edwin Church",
        "1877",
        "center",
        "https://api.nga.gov/iiif/9d96691b-10b2-44c9-8670-a642e0cd9ce2/full/!2560,2560/0/default.jpg"
    ),
    picture!(
        National,
        "siout-egypt",
        "Siout, Egypt",
        "Sanford Robinson Gifford",
        "1874",
        "center",
        "https://api.nga.gov/iiif/aa4304ee-6168-4bde-99fd-d3416dd4b527/full/!2560,2560/0/default.jpg"
    ),
    picture!(
        National,
        "green-wheat-fields-auvers",
        "Green Wheat Fields, Auvers",
        "Vincent van Gogh",
        "1890",
        "center",
        "https://api.nga.gov/iiif/b479275a-4f8a-4702-83c2-9dcc4cbe60ce/full/!2560,2560/0/default.jpg"
    ),
    picture!(
        National,
        "keelmen-by-moonlight",
        "Keelmen by Moonlight",
        "J. M. W. Turner",
        "1835",
        "center",
        "https://api.nga.gov/iiif/c1e33e8d-ffe4-4d20-a267-87ffcf94f7ce/full/!2560,2560/0/default.jpg"
    ),
    picture!(
        National,
        "the-shipwreck",
        "The Shipwreck",
        "Claude-Joseph Vernet",
        "1772",
        "center",
        "https://api.nga.gov/iiif/e5783ee7-1f28-4a83-95ad-e7907a34202e/full/!2560,2560/0/default.jpg"
    ),
    picture!(
        Rijks,
        "the-night-watch",
        "The Night Watch",
        "Rembrandt van Rijn",
        "1642",
        "center",
        "https://iiif.micr.io/PJEZO/full/2560,/0/default.jpg"
    ),
    picture!(
        Rijks,
        "winter-landscape-with-ice-skaters",
        "Winter Landscape with Ice Skaters",
        "Hendrick Avercamp",
        "c. 1608",
        "center",
        "https://iiif.micr.io/aXnzA/full/2560,/0/default.jpg"
    ),
    picture!(
        Rijks,
        "the-milkmaid",
        "The Milkmaid",
        "Johannes Vermeer",
        "c. 1660",
        "center",
        "https://iiif.micr.io/QkOGy/full/2560,/0/default.jpg"
    ),
    picture!(
        Rijks,
        "the-threatened-swan",
        "The Threatened Swan",
        "Jan Asselijn",
        "c. 1650",
        "center",
        "https://iiif.micr.io/hZepb/full/2560,/0/default.jpg"
    ),
    picture!(
        Rijks,
        "the-windmill-at-wijk-bij-duurstede",
        "The Windmill at Wijk bij Duurstede",
        "Jacob van Ruisdael",
        "c. 1668–1670",
        "center",
        "https://iiif.micr.io/XWEFp/full/2560,/0/default.jpg"
    ),
    picture!(
        Rijks,
        "a-pelican-and-other-birds",
        "A Pelican and Other Birds",
        "Melchior d'Hondecoeter",
        "c. 1680",
        "center",
        "https://iiif.micr.io/BaFQb/full/2560,/0/default.jpg"
    ),
    picture!(
        Rijks,
        "ships-in-distress-in-a-heavy-storm",
        "Ships in Distress in a Heavy Storm",
        "Willem van de Velde II",
        "c. 1707",
        "center",
        "https://iiif.micr.io/eBrWZ/full/2560,/0/default.jpg"
    ),
    picture!(
        Nasa,
        "earthrise",
        "Earthrise",
        "Apollo 8",
        "1968",
        "center",
        "https://images-assets.nasa.gov/image/as08-14-2383/as08-14-2383~orig.jpg"
    ),
    picture!(
        Nasa,
        "the-blue-marble",
        "The Blue Marble",
        "Apollo 17",
        "1972",
        "center",
        "https://images-assets.nasa.gov/image/as17-148-22727/as17-148-22727~orig.jpg"
    ),
    picture!(
        Nasa,
        "untethered",
        "Untethered",
        "Space Shuttle Challenger",
        "1984",
        "top",
        "https://images-assets.nasa.gov/image/s84-27017/s84-27017~orig.jpg"
    ),
    picture!(
        Nasa,
        "the-day-the-earth-smiled",
        "The Day the Earth Smiled",
        "Cassini",
        "2013",
        "center",
        "https://images-assets.nasa.gov/image/PIA17172/PIA17172~orig.jpg"
    ),
    picture!(
        Nasa,
        "cosmic-cliffs",
        "Cosmic Cliffs",
        "Webb: NASA, ESA, CSA, STScI",
        "2022",
        "center",
        "https://images-assets.nasa.gov/image/carina_nebula/carina_nebula~large.jpg"
    ),
    picture!(
        Nasa,
        "blue-marble-2012",
        "Blue Marble, 2012",
        "Suomi NPP",
        "2012",
        "center",
        "https://images-assets.nasa.gov/image/PIA18033/PIA18033~orig.jpg"
    ),
    picture!(
        Nasa,
        "mystic-mountain",
        "Mystic Mountain",
        "Hubble: NASA, ESA, STScI",
        "2010",
        "center",
        "https://images-assets.nasa.gov/image/PIA15985/PIA15985~orig.jpg"
    ),
    picture!(
        Nasa,
        "pillars-of-creation",
        "Pillars of Creation",
        "Hubble: NASA, ESA, STScI",
        "2014",
        "center",
        "https://images-assets.nasa.gov/image/GSFC_20171208_Archive_e000842/GSFC_20171208_Archive_e000842~large.jpg"
    ),
    picture!(
        Nasa,
        "heart-of-orion",
        "Heart of Orion",
        "Hubble and Spitzer: NASA, JPL-Caltech, STScI",
        "2006",
        "center",
        "https://images-assets.nasa.gov/image/PIA01322/PIA01322~orig.jpg"
    ),
    picture!(
        Nasa,
        "wing-of-the-small-magellanic-cloud",
        "Wing of the Small Magellanic Cloud",
        "Chandra, Hubble and Spitzer: NASA, CXC, JPL-Caltech, STScI",
        "2013",
        "center",
        "https://images-assets.nasa.gov/image/PIA16884/PIA16884~orig.jpg"
    ),
    picture!(
        Nasa,
        "aurora-from-the-space-station",
        "Aurora from the Space Station",
        "Expedition 62",
        "2020",
        "center",
        "https://images-assets.nasa.gov/image/iss062e148363/iss062e148363~orig.jpg"
    ),
    picture!(
        Nasa,
        "a-splendor-seldom-seen",
        "A Splendor Seldom Seen",
        "Cassini: NASA, JPL-Caltech, Space Science Institute",
        "2012",
        "center",
        "https://images-assets.nasa.gov/image/PIA14934/PIA14934~orig.jpg"
    ),
    picture!(
        Nasa,
        "earth-over-the-moon",
        "Earth over the Moon",
        "Apollo 11",
        "1969",
        "center",
        "https://images-assets.nasa.gov/image/as11-44-6550/as11-44-6550~orig.jpg"
    ),
    picture!(
        Nasa,
        "city-lights",
        "City Lights",
        "Expedition 40",
        "2014",
        "center",
        "https://images-assets.nasa.gov/image/iss040e091208/iss040e091208~orig.jpg"
    ),
    picture!(
        Nasa,
        "the-helix-nebula",
        "The Helix Nebula",
        "Spitzer and GALEX: NASA, JPL-Caltech",
        "2012",
        "center",
        "https://images-assets.nasa.gov/image/PIA15817/PIA15817~orig.jpg"
    ),
    picture!(
        Nasa,
        "the-helix-in-infrared",
        "The Helix in Infrared",
        "Spitzer: NASA, JPL-Caltech",
        "2007",
        "center",
        "https://images-assets.nasa.gov/image/PIA09962/PIA09962~orig.jpg"
    ),
];

#[derive(Default)]
pub struct Coming(pub Option<(&'static str, Task<()>)>);

impl Global for Coming {}

pub fn coming(cx: &App) -> Option<&'static str> {
    Some(cx.try_global::<Coming>()?.0.as_ref()?.0)
}

pub fn small(name: &str) -> Option<&'static [u8]> {
    let id = name.strip_suffix(".webp")?;
    PICTURES.iter().find(|p| p.id == id).map(|p| p.small)
}

fn shelf() -> PathBuf {
    crate::data_dir().join("wallpapers")
}

impl Picture {
    pub fn path(&self) -> PathBuf {
        shelf().join(format!("{}.jpg", self.id))
    }

    pub fn preview(&self) -> SharedString {
        format!("walls/{}.webp", self.id).into()
    }

    pub fn credit(&self) -> String {
        let house = self.house.title();
        format!("{}. {}, {}. {house}.", self.title, self.by, self.year)
    }

    pub fn bring(&self) -> Result<PathBuf, String> {
        let path = self.path();
        if path.is_file() {
            return Ok(path);
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .https_only(true)
            .max_redirects(4)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(120)))
            .user_agent("Gray")
            .build()
            .into();
        let house = self.house.title();
        let said = |e: ureq::Error| match e {
            ureq::Error::StatusCode(code) => {
                format!("{house} answered with error {code}. Try again in a minute.")
            }
            _ => format!("{house} could not be reached. Check your connection and try again."),
        };
        let mut answer = agent.get(self.url).call().map_err(said)?;
        let raw = answer
            .body_mut()
            .with_config()
            .limit(LARGEST_FILE)
            .read_to_vec()
            .map_err(said)?;
        let kept = hexart::shrunk(&raw, 92).ok_or("The picture could not be read.")?;
        shelve(&shelf(), self.id, &kept)
    }
}
