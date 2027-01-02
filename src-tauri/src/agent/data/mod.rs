//! What a turn's tools read, and the views `show_data` draws of it (the
//! web's `data_results.py`, `data_table.py` and `data_shapes.py`).
//!
//! Every figure in such a view comes from the stored answer of a read: the
//! model names a result and a shape, and code does the rest.
//!
//! | Module | What it holds |
//! | --- | --- |
//! | [`results`] | the turn's reads, kept under the label the model is shown |
//! | [`keys`] | what a column's figures are, by the words of its key |
//! | [`times`] | a time cell read, and written as text or for an axis |
//! | [`table`] | an answer read as rows and columns |
//! | [`text`] | such a view as lines of text, for a chat app |
//! | [`shapes`] | whether a table fits a shape, and the view that draws it |
//! | [`text`] | such a view as lines of text or as Markdown |
//! | [`dashboard`] | the figures the cards of a dashboard show, as tables of text |
//! | [`shown`] | a dashboard's figure as it is drawn: its unit, decimals and scale |
//! | [`drawn`] | every table of what an answer drew, for a report sent as text |
//!
//! Nothing here reads the account, the market or a file: the market
//! calendar's sessions and the time are given ([`shapes::Market`]).

pub mod dashboard;
pub mod drawn;
pub mod keys;
pub mod results;
pub mod shapes;
pub mod shown;
pub mod table;
pub mod text;
pub mod times;
