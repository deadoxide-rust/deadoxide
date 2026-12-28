# msmain: the ORIGINAL MainScreenState.main over tests/msmain_cases.txt (its window, native and file calls redirected to
# the probe), then its console.txt stream
sel msmain && run_case msmain MainScreenStateMainProbe "$HERE/tests/msmain_cases.txt"
