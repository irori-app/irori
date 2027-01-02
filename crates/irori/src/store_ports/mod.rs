//! Implementations of `irori_ui::store_ports::*` wired to concrete stores.

macro_rules! move_fields {
    ($src:expr => $($dst:ident)::+ { $($f:ident),* $(,)? $(; $($extra:tt)*)? }) => {
        $($dst)::+ { $($f: $src.$f,)* $($($extra)*)? }
    };
}
pub(crate) use move_fields;

macro_rules! clone_fields {
    ($src:expr => $($dst:ident)::+ { $($f:ident),* $(,)? $(; $($extra:tt)*)? }) => {
        $($dst)::+ { $($f: $src.$f.clone(),)* $($($extra)*)? }
    };
}

macro_rules! bidir_enum {
    ($from:ident, $to:ident, $a:ident, $b:ident, { $($v:ident $( ( $($t:ident),+ ) )? $( { $($f:ident),+ } )?),+ $(,)? }) => {
        fn $from(x: $a) -> $b {
            match x { $($a::$v $( ( $($t),+ ) )? $( { $($f),+ } )? => $b::$v $( ( $($t),+ ) )? $( { $($f),+ } )?),+ }
        }
        fn $to(x: $b) -> $a {
            match x { $($b::$v $( ( $($t),+ ) )? $( { $($f),+ } )? => $a::$v $( ( $($t),+ ) )? $( { $($f),+ } )?),+ }
        }
    };
}

macro_rules! oneway_enum {
    ($fn:ident, $a:ident => $b:ident, { $($v:ident $( ( $($t:ident),+ ) )? $( { $($f:ident),+ } )?),+ $(,)? }) => {
        fn $fn(x: $a) -> $b {
            match x { $($a::$v $( ( $($t),+ ) )? $( { $($f),+ } )? => $b::$v $( ( $($t),+ ) )? $( { $($f),+ } )?),+ }
        }
    };
}

macro_rules! wire_ports {
    ($($(#[$c:meta])? $m:ident => ($cell:ident, $set:ident, $get:ident, $e:ident);)*) => {
        $($(#[$c])? mod $m;)*
        /// Install every compiled store port into `irori_ui::store_ports`.
        pub fn install(cx: &mut gpui_kit::App) {
            $($(#[$c])? if let Some(s) = crate::stores::$cell.get() { irori_ui::store_ports::$set(Some($m::new(s.$e())), cx); })*
            irori_ui::store_ports::install_extensions_port(
                Some(std::sync::Arc::new(crate::stores::build_extension_store)),
                cx,
            );
        }
        #[cfg(test)] fn assert_all_none(cx: &gpui_kit::App) { $(assert!(irori_ui::store_ports::$get(cx).is_none());)* }
    };
}

wire_ports! {
    #[cfg(feature = "store-battlenet")] battlenet => (BATTLENET, install_battlenet_port, battlenet_port, clone);
    #[cfg(feature = "store-epic")] epic => (EPIC, install_epic_port, epic_port, main);
    #[cfg(feature = "store-gog")] gog => (GOG, install_gog_port, gog_port, clone);
    #[cfg(feature = "store-launchers")] launchers => (LAUNCHERS, install_launchers_port, launchers_port, clone);
    #[cfg(feature = "store-steam")] steam => (STEAM, install_steam_port, steam_port, clone);
    #[cfg(feature = "store-recomp")] recomp => (RECOMP, install_recomp_port, recomp_port, clone);
    #[cfg(feature = "store-emulation")] emulation => (EMULATION, install_emulation_port, emulation_port, clone);
    sideload => (SIDELOAD, install_sideload_port, sideload_port, clone);
}

#[cfg(test)]
mod tests;
