# every sound script (GameSoundScript.Load) and the GameSounds registry as the booted server holds them, then crafted
# Load bodies and GameSounds calls (tests/sounds_cases.txt); the second argument is the Rust side's scratch folder for
# the sounds.ini those commands write (the probe writes into the server's own cache folder)
sel sounds && server_case sounds SoundsProbe "$HERE/tests/sounds_cases.txt" "$HERE/target/oracle/pz-oracle-sounds-rust"
