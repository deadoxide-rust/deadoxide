sel items && { $PY tools/gen_item_params.py >/dev/null; server_case items ItemsProbe "$HERE/target/oracle/item_fields.txt"; }
