# Sourced by run-sim.sh and run-device.sh: what an example is called on iOS. In: crate (the
# example's package, `--example`). Out: name (under the icon), bundle (the .app's file name),
# bundle_id (net.drawnui.<crate>), launch_color (the launch screen, RRGGBB, before the app runs;
# match the app's `Ui::background`, which the view behind the canvas takes from then on).
launch_color=000000
# The example's folder (icon.ico or icon.png), its assets, and the orientations it supports.
example_dir="examples/$crate"
assets_dir="examples/$crate/assets"
orientations="Portrait LandscapeLeft LandscapeRight"
case "$crate" in
    hellorust) name=HelloRust; bundle=HelloRust ;;
    dungeon) name="Dungeon Run"; bundle=DungeonRun; launch_color=000000 ;;
    gallery3d) name="DrawnUI 3D"; bundle=DrawnUI3D; launch_color=0E1018 ;;
    worldcheck-android) name=WorldCheck; bundle=WorldCheck; launch_color=1A3659 ;;
    coast-ios) name="Coast"; bundle=Coast; launch_color=08111E; example_dir=examples/coast/ios
        assets_dir=examples/coast/assets; orientations="LandscapeRight LandscapeLeft" ;;
    *) name="$crate"; bundle="$crate" ;;
esac
bundle_id="net.drawnui.${crate%-ios}"
