# options: the ORIGINAL Core.loadOptions (and the saveOptions it ends with) over each hand-written options.ini of
# tests/options_cases, a fresh Core and fresh statics per case: the options, the statics it sets, the file written back
sel options && run_case options OptionsProbe "$HERE_J/target/oracle/options-scratch" "$HERE_J/tests/options_cases"
