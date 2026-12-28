# loadingqueue: the ORIGINAL LoadingQueueState over tests/loadingqueue_cases.txt (its network, joypad, keyboard, sound
# and GL calls and LoadingQueueUI redirected to the probe)
sel loadingqueue && run_case loadingqueue LoadingQueueProbe "$HERE/tests/loadingqueue_cases.txt"
