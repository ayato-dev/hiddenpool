# How the disk image looks when somebody opens it: the program on the left, the folder it goes
# into on the right, and the pool behind them. For dmgbuild, see installer/package.sh; the pictures
# come from crates/hp-ui/src/drawn, and film.rs there has to agree with the numbers here.
#
#   dmgbuild -s installer/macos/image.py -D app=<HiddenPool.app> -D here=installer/macos \
#     HiddenPool <image>
app = defines["app"]  # noqa: F821, dmgbuild gives it
here = defines["here"]  # noqa: F821

format = "UDZO"
filesystem = "HFS+"
files = [app]
symlinks = {"Applications": "/Applications"}

# The disk on the desktop while the image is open.
icon = here + "/disk.icns"

# An animated PNG: Finder plays it. It is twice as large as the window and says so in itself.
background = here + "/background.png"
window_rect = ((200, 180), (660, 440))
icon_size = 112
text_size = 13
icon_locations = {"HiddenPool.app": (170, 288), "Applications": (490, 288)}

default_view = "icon-view"
show_status_bar = False
show_tab_view = False
show_toolbar = False
show_pathbar = False
show_sidebar = False
show_icon_preview = False
include_icon_view_settings = True
arrange_by = None
