//! Photon change: bounds on how much tree one message can build.

use html5ever::{
    tokenizer::{Token, TokenSink, TokenSinkResult},
    tree_builder::{TreeBuilder, TreeSink},
};

use crate::{Html, NodeRef};

/// The nesting past which the rest of a message is read as plain text.
///
/// The Matrix specification has clients keep 100 levels, so no message meant to be read gets here.
pub(crate) const MAX_DEPTH: usize = 256;

/// The number of nodes past which the rest of a message is read as plain text.
///
/// An event holds at most 64 KiB, and it takes at least two bytes to spell out a node, so only
/// markup that makes the parser repeat itself gets here.
pub(crate) const MAX_NODES: usize = 64 * 1024;

/// Passes tokens to the tree builder until the tree reaches a limit, then passes only the text.
pub(crate) struct LimitedTreeBuilder(pub(crate) TreeBuilder<NodeRef, Html>);

impl TokenSink for LimitedTreeBuilder {
    type Handle = NodeRef;

    fn process_token(&self, token: Token, line_number: u64) -> TokenSinkResult<NodeRef> {
        if self.0.sink.is_full() && matches!(token, Token::TagToken(_) | Token::CommentToken(_)) {
            return TokenSinkResult::Continue;
        }

        self.0.process_token(token, line_number)
    }

    fn end(&self) {
        self.0.end();
    }

    fn adjusted_current_node_present_but_not_in_html_namespace(&self) -> bool {
        self.0.adjusted_current_node_present_but_not_in_html_namespace()
    }
}

impl LimitedTreeBuilder {
    /// Finish building and return the tree.
    pub(crate) fn finish(self) -> Html {
        self.0.sink.finish()
    }
}
