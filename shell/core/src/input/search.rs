#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SelectionMove {
    Previous,
    Next,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CursorMove {
    Home,
    End,
    Previous,
    Next,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QueryEdit {
    DeleteBackward,
    DeletePreviousWord,
    DeleteForward,
    MoveCursor(CursorMove),
    SelectAll,
}
