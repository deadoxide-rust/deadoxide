//! pz-dump luasupers: the names the port's `instanceof` answers true to, against LuaSupersProbe.java.

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    use zomboid_engine::zombie::lua::exposed_boot::CLASS_SUPERS;
    (a.get(1).map(String::as_str) == Some("luasupers"))
        .then(|| Ok(CLASS_SUPERS.replace("\r\n", "\n")))
}
