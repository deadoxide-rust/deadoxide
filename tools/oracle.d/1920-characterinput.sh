# Aim, run and sprint from the keys (CharacterInputComponent.updateToggleButtons, IsoPlayer.UpdateInputState): held,
# toggled, and the double tap that sprints; the aim on a key and on a mouse button. The probe waits 0.45 s for each late
# frame, about 45 s in all.
sel characterinput && run_case characterinput CharacterInputProbe
