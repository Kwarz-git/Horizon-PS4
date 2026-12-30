//! Links RADV and ps4-kit's presenter.

include!("../mesa/link.rs");

fn main() {
    let mesa = link_radv();
    build_presenter(&mesa);
}
