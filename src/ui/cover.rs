//! A game's store image. Each loads by itself, and only once it is on screen.

use std::path::PathBuf;

use windows_reactor::{Component, ComponentContext, Image, Stretch, View, ViewContext};

use crate::{covers, load::Load};

#[derive(Clone, PartialEq)]
pub struct Source {
    pub url: String,
    pub file: PathBuf,
}

pub struct Cover(Load<PathBuf>);

impl Component for Cover {
    type Input = Source;
    type Message = Result<PathBuf, String>;

    fn create(source: &Source, context: &ComponentContext<Self>) -> Self {
        let Source { url, file } = source.clone();
        if file.is_file() {
            return Self(Load::Ready(file));
        }
        Self(Load::start(context, |loaded| loaded, move || covers::download(&url, &file).map(|()| file)))
    }

    fn input_changed(&mut self, source: &Source, context: &ComponentContext<Self>) {
        *self = Self::create(source, context);
    }

    fn update(&mut self, loaded: Self::Message, _: &ComponentContext<Self>) {
        self.0 = loaded.into();
    }

    fn view(&self, _: &Source, _: &mut ViewContext<Self>) -> View {
        let image = match &self.0 {
            Load::Ready(file) => Image::new().source_file(file).unwrap_or_default(),
            Load::Pending(_) | Load::Failed(_) => Image::new(),
        };
        image.stretch(Stretch::UniformToFill).into()
    }
}
