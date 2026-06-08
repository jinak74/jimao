mod credits;
mod movie_list;
mod page;

pub use credits::{CreditLine, CreditsLayoutFlags, parse_credits};
pub use movie_list::{
    FAMILY_LIST_ID, MOVIE_LIST_DIALOG, MOVIE_LIST_PAGE, MOVIE_LIST_PROMPT, MOVIE_LIST_TOOLTIP_KEY,
    MovieCatalog, MovieEntry,
    MovieListLayout, MovieListState, MovieProgress, PLAY_MOVIE_CONTROL,
    build_family_list, compute_movie_list_layout, compute_wide_movie_list_layout,
    movie_list_nodes,
    family_list_node, family_list_selected, find_family_list, retained_movie_row,
    set_family_list,
};
pub use page::{MOVIES_CREDITS_PAGE, MoviesCreditsAction, action_for_control, compute_layout};
