# dmgbuild settings for the Pled Harness disk image (read by `dmgbuild -s`, run on the Mac by
# bundle.sh). dmgbuild writes the Finder's .DS_Store itself, so no Finder (and no GUI session)
# is needed, which an ssh session does not have.
#   -D app=<path of the signed .app>
#   -D background=<path of background.png>   (background@2x.png next to it is picked up as the
#                                             Retina half; dmg-background.svg is the source)
# The coordinates are in step with dmg-background.svg: the app icon is centred on (150, 190),
# the Applications link on (450, 190), 128 px icons, an arrow between them.
import os.path

app = defines["app"]  # noqa: F821  (`defines` is injected by dmgbuild)
app_name = os.path.basename(app)

IMAGE_W, IMAGE_H = 600, 400
TITLE_BAR = 22  # the window's height counts the title bar, the background image does not

format = "UDZO"
filesystem = "HFS+"
files = [app]
symlinks = {"Applications": "/Applications"}
icon_locations = {app_name: (150, 190), "Applications": (450, 190)}

background = defines["background"]  # noqa: F821
window_rect = ((200, 120), (IMAGE_W, IMAGE_H + TITLE_BAR))
default_view = "icon-view"
icon_size = 128
text_size = 13
arrange_by = None
show_status_bar = False
show_tab_view = False
show_toolbar = False
show_pathbar = False
show_sidebar = False
