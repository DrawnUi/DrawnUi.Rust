# add3d test models

Made by `make_test_models.py` (run it again to remake them).

- `snake100.glb`: a skin of 100 joints that waves. Joints 0-63 are green, 64-99 orange. Right: one
  smooth wave from end to end. Wrong (a renderer moving fewer joints): the orange tail stays
  straight and torn off. Its animation is named `CharacterArmature|Flying_Idle`, so it can stand in
  for the gallery's `dragon.glb` (Boss fight tab).
- `gift_unlit.glb`: the gallery's gift chest with `KHR_materials_unlit` on every material. Right:
  flat colors with no shading or shadow on the chest; it stands in for `gift.glb` ("Reward" card).
