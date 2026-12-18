// Not compiled: input for the view-trait checker's own test. Each marked item breaks a rule.

pub trait GoodView {
    const SUPPORTED: bool = true;
    fn show(&mut self, text: &str);
}

pub trait ProvidedMethodView {
    fn show(&mut self, text: &str) {
        drop(text);
    }
}

pub trait ProvidedConstView {
    const SUPPORTED: bool = true;
    const LIMIT: usize = 4;
}

pub trait NotAViewSoUnchecked {
    fn helper(&self) -> u8 {
        0
    }
}

pub trait FrameSink {
    fn clear(&mut self) {}
}

pub mod nested {
    pub trait NestedView {
        fn show(&mut self) {}
    }
}

macro_rules! hidden {
    () => {
        pub trait HiddenView {}
    };
}

pub trait ProvidedRowParts {
    fn header(&mut self) {}
}
