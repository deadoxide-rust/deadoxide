sel los && server_case los LosProbe 129 182
sel losdoors && { server_case los LosProbe 129 182 toggle; cp tests/golden/engine/los.$OS.sha256 tests/golden/engine/losdoors.$OS.sha256 2>/dev/null; server_case los LosProbe 129 182; }
