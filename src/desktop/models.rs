use anyhow::Result;

use crate::element::{ElementReader, ElementRegistry};
use crate::input::InputDriver;
use crate::view::ViewBook;
use crate::watch::Recording;
use crate::window::{ConsoleCommands, OpenRequest, RestlessApps, RestlessPlaces, StartedApp};

pub type Opener = Box<dyn Fn(&OpenRequest) -> Result<StartedApp> + Send>;

pub struct Desktop {
    pub views: ViewBook,
    pub element_reader: ElementReader,
    pub elements: ElementRegistry,
    pub input: InputDriver,
    pub recording: Option<Recording>,
    pub restless_apps: RestlessApps,
    pub restless_places: RestlessPlaces,
    pub commands: ConsoleCommands,
    pub opener: Opener,
}

impl Desktop {
    pub fn new(opener: Opener) -> Result<Self> {
        Ok(Self {
            views: ViewBook::default(),
            element_reader: ElementReader::new()?,
            elements: ElementRegistry::default(),
            input: InputDriver::default(),
            recording: None,
            restless_apps: RestlessApps::default(),
            restless_places: RestlessPlaces::default(),
            commands: ConsoleCommands::default(),
            opener,
        })
    }
}
