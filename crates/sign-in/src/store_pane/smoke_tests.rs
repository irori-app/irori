//! Offline desktop smoke test. Run on a real compositor with a temporary
//! HOME, e.g. GDK_BACKEND=wayland cargo test -p irori-sign-in --lib
//! offline_store_checkout -- --ignored --test-threads=1.

use super::*;
use serde_json::json;

#[test]
#[ignore = "requires a desktop display and a working WebKit sandbox"]
fn offline_store_checkout() {
    gtk::init().unwrap();
    let context = WebContext::new_ephemeral();
    context.set_sandbox_enabled(true);
    let pane = Pane::new(WebView::with_context(&context));
    pane.window.show_all();
    pane.main.view.grab_focus();
    pane.command(json!({"op":"size","w":812,"h":538})).unwrap();
    pane.main.view.load_html(r##"<!doctype html><meta charset="utf-8">
<style>body{margin:0}button{cursor:pointer}button,input{width:200px;height:60px;display:block}</style>
<button onclick="document.title='cart';document.querySelector('input').focus()">Add</button>
<input oninput="if(this.value==='ok')document.title='typed'">
<button onclick="checkout()">Checkout</button>
<a style="display:block;width:200px;height:60px" href="#games">Games</a>
<div style="height:2000px"></div>
<script>
onscroll=()=>document.title='scrolled';
function checkout(){
 const popup=window.open('about:blank');
 if(popup)popup.document.write('<title>confirm</title><button style="width:160px;height:60px;cursor:pointer" onclick="window.close()">Confirm</button>');
}
document.title='ready';
</script>"##,Some("https://store.invalid/"));
    let until = Instant::now() + Duration::from_secs(10);
    let wait = |predicate: &dyn Fn() -> bool| {
        while !predicate() {
            assert!(
                Instant::now() < until,
                "timed out waiting for offline storefront"
            );
            gtk::main_iteration_do(false);
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let title = |name: &str| pane.active().title().as_deref() == Some(name);
    let click = |y: i32| {
        for op in ["down", "up"] {
            pane.command(json!({"op":op,"x":35.5,"y":y,"state":if op=="up" {256} else {0}}))
                .unwrap();
        }
    };
    wait(&|| title("ready") && pane.window.allocated_width() == 812);
    let hover = |y: i32, name: &str| {
        pane.command(json!({"op":"move","x":35.5,"y":y})).unwrap();
        wait(&|| pane.cursor.get() == name);
    };
    hover(25, "pointer");
    hover(90, "text");
    hover(215, "pointer");
    hover(300, "default");
    hover(25, "pointer");
    click(25);
    wait(&|| title("cart"));
    for key in ["o", "k"] {
        for op in ["key", "release"] {
            pane.command(json!({"op":op,"key":key})).unwrap();
        }
    }
    wait(&|| title("typed"));
    click(150);
    wait(&|| title("confirm") && pane.active().allocated_width() == 812);
    hover(25, "pointer");
    click(25);
    wait(&|| title("typed") && pane.popup.borrow().is_none());
    pane.command(json!({"op":"scroll","x":60,"y":250,"dy":2}))
        .unwrap();
    wait(&|| title("scrolled"));
}
