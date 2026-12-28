# the port formats dates in UTC (a player's time zone is not ported), so the original runs there too
if sel saveinfo; then jvm_extra=-Duser.timezone=UTC; game_case saveinfo SaveInfoProbe "$HERE/tests/saveinfo_cases.txt"; jvm_extra=; fi
