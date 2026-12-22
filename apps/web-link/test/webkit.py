"""WebKitGTK, the engine Safari is built on, driven by browsers.mjs.

Reads one JSON command per line on stdin and answers each with a line on stdout.
Needs the GObject bindings (gir1.2-webkit2-4.1) and a display, or xvfb-run.
"""

import json
import sys
import threading

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("WebKit2", "4.1")
from gi.repository import GLib, Gtk, WebKit2  # noqa: E402

data, downloads = sys.argv[1:3]


def answer(**message):
    print(json.dumps(message), flush=True)


manager = WebKit2.WebsiteDataManager(base_data_directory=data, base_cache_directory=data)
context = WebKit2.WebContext.new_with_website_data_manager(manager)


def on_download(_context, download):
    def decide(download, name):
        download.set_destination(GLib.filename_to_uri(f"{downloads}/{name}", None))
        return True

    download.connect("decide-destination", decide)


context.connect("download-started", on_download)
view = WebKit2.WebView.new_with_context(context)
# Without this, WebKit asks for an OpenGL context that an offscreen window lacks.
view.get_settings().set_hardware_acceleration_policy(WebKit2.HardwareAccelerationPolicy.NEVER)
# Offscreen: nothing appears on the desktop of whoever runs the tests.
window = Gtk.OffscreenWindow()
window.set_default_size(1280, 900)
window.add(view)
window.show_all()


def on_load(_view, event):
    if event == WebKit2.LoadEvent.FINISHED:
        answer(loaded=True)


def on_failed(_view, _event, uri, error):
    print(f"{uri}: {error.message}", file=sys.stderr)
    return False


view.connect("load-changed", on_load)
view.connect("load-failed", on_failed)


def evaluated(view, result):
    try:
        answer(value=view.call_async_javascript_function_finish(result).to_string())
    except GLib.Error as error:
        answer(error=error.message)


def run(command):
    if "url" in command:
        view.load_uri(command["url"])
    else:
        view.call_async_javascript_function(command["body"], -1, None, None, None, None, evaluated)
    return False


def read():
    for line in sys.stdin:
        GLib.idle_add(run, json.loads(line))
    GLib.idle_add(Gtk.main_quit)


threading.Thread(target=read, daemon=True).start()
answer(ready=True)
Gtk.main()
