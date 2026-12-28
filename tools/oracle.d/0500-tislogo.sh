# tislogo: TISLogoState.enter and update, the original class allocated without its constructor, over scripted runs;
# then its constructor, render, renderAttribution and exit with the texture and GL calls redirected to the probe
# (fpsMultiplier, one click or key on one frame): stage, screen, alpha, targetAlpha, logoDisplayTime per frame
sel tislogo && run_case tislogo TISLogoProbe
