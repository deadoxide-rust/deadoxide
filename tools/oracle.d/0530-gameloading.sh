# gameloading: the ORIGINAL GameLoadingState and ScreenFader over tests/gameloading_cases.txt (every call out of them
# redirected to the probe; the loading thread is not started, its `run` is called on the probe's thread)
sel gameloading && run_case gameloading GameLoadingProbe "$HERE/tests/gameloading_cases.txt"
