//! zombie.core.opengl.ShaderProgram and ShaderUnit without a driver: which GLSL texts make up a program and in which
//! order they are given to `glShaderSource`. NOT PORTED: glCompileShader and what follows it (the client draws with its
//! own WGSL), the file watchers, and the rewriting for a driver without OpenGL 3.3 (Core.getUseOpenGL21).
use crate::java;

/// zombie.core.opengl.ShaderUnit.Type
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitType {
    Vert,
    Frag,
}

/// zombie.core.opengl.ShaderUnit: a file and its text with the headers in it.
#[derive(Clone, Debug)]
pub struct ShaderUnit {
    pub file_name: String,
    pub unit_type: UnitType,
    pub source: String,
}

/// zombie.core.opengl.ShaderProgram: the units in the order they are compiled.
#[derive(Clone, Debug, Default)]
pub struct ShaderProgram {
    pub name: String,
    pub units: Vec<ShaderUnit>,
    /// `addShader`'s units, compiled or not
    added: Vec<(String, UnitType)>,
}

/// IndieFileLoader.getStreamReader over the game's files, by the name the shaders use.
pub type Files<'a> = &'a dyn Fn(&str) -> Result<Vec<u8>, String>;

impl ShaderProgram {
    /// zombie.core.opengl.ShaderProgram.createShaderProgram and compile, up to the driver.
    pub fn compile(
        name: &str,
        is_static: bool,
        is_instanced: bool,
        files: Files,
        line_separator: &str,
    ) -> Result<ShaderProgram, String> {
        if name.contains("..") {
            return Err(format!(
                "java.lang.IllegalArgumentException: Invalid shader name: {name}"
            ));
        }
        let mut program = ShaderProgram {
            name: name.to_string(),
            ..Default::default()
        };
        let stat = if is_static { "_static" } else { "" };
        let inst = if is_instanced { "_instanced" } else { "" };
        let roots = [
            (
                format!("media/shaders/{name}{stat}{inst}.vert"),
                UnitType::Vert,
            ),
            (format!("media/shaders/{name}{inst}.frag"), UnitType::Frag),
        ];
        program.added.extend(roots.clone());
        // compileAllShaderUnits
        for (file, unit_type) in roots {
            program
                .compile_unit(&file, unit_type, files, line_separator)
                .map_err(|e| {
                    format!(
                        "{e}\nFailed to create Shader: {name} Shader unit failed to compile: {file}"
                    )
                })?;
        }
        Ok(program)
    }

    /// zombie.core.opengl.ShaderUnit.compile: the `.glsl` of every header it includes first, as units of their own.
    fn compile_unit(
        &mut self,
        file: &str,
        unit_type: UnitType,
        files: Files,
        line_separator: &str,
    ) -> Result<(), String> {
        let mut includes = Vec::new();
        let source = load_shader_file(file, &mut includes, files, line_separator)?;
        for include in includes {
            let shader_file = format!("{include}.glsl");
            // addShader: one unit per file and type
            let unit = (shader_file, unit_type);
            if self.added.contains(&unit) {
                continue;
            }
            self.added.push(unit.clone());
            self.compile_unit(&unit.0, unit_type, files, line_separator)
                .map_err(|e| {
                    format!(
                        "{e}\n{file}> Included shader unit failed to compile: {}",
                        unit.0
                    )
                })?;
        }
        self.units.push(ShaderUnit {
            file_name: file.to_string(),
            unit_type,
            source,
        });
        Ok(())
    }
}

/// zombie.core.opengl.ShaderUnit.loadShaderFile: what stands before `#version` goes.
fn load_shader_file(
    file: &str,
    includes: &mut Vec<String>,
    files: Files,
    line_separator: &str,
) -> Result<String, String> {
    let code = pre_process_shader_file(file, includes, files, line_separator)?;
    Ok(match code.find("#version") {
        Some(at) => code[at..].to_string(),
        None => code,
    })
}

/// zombie.core.opengl.ShaderUnit.preProcessShaderFile
fn pre_process_shader_file(
    file: &str,
    includes: &mut Vec<String>,
    files: Files,
    nl: &str,
) -> Result<String, String> {
    let text =
        files(file).map_err(|e| format!("Failed reading shader code. fileName:{file} {e}"))?;
    let text = String::from_utf8_lossy(&text);
    let mut code = String::new();
    for line in read_lines(&text) {
        let line = java::trim(line);
        let included = match line.strip_prefix("#include ") {
            Some(raw) => process_include_line(file, &mut code, line, raw, nl, includes, files)?,
            None => false,
        };
        if !included {
            code.push_str(line);
            code.push_str(nl);
        }
    }
    Ok(code)
}

/// java.io.BufferedReader.readLine: a line ends at \n, \r or \r\n; no empty line after the last end.
fn read_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let end = rest.find(['\n', '\r']).unwrap_or(rest.len());
        lines.push(&rest[..end]);
        let skip = if rest[end..].starts_with("\r\n") {
            2
        } else {
            1
        };
        rest = rest.get(end + skip..).unwrap_or("");
    }
    lines
}

/// zombie.core.opengl.ShaderUnit.processIncludeLine: false leaves the line as it is.
fn process_include_line(
    file: &str,
    code: &mut String,
    line: &str,
    raw: &str,
    nl: &str,
    includes: &mut Vec<String>,
    files: Files,
) -> Result<bool, String> {
    if !(raw.starts_with('"') && raw.ends_with('"')) {
        eprintln!("{file}> include needs to be in quotes: {raw}");
        return Ok(false);
    }
    // a lone quote: String.substring(1, 0) throws, and the file fails to read
    let entry = (raw.get(1..raw.len() - 1)).ok_or("java.lang.StringIndexOutOfBoundsException")?;
    let entry = java::trim(entry);
    let entry = entry.replace('\\', "/").to_lowercase();
    if entry.contains(':') {
        eprintln!("{file}> include cannot have ':' characters. {raw}");
        return Ok(false);
    }
    if entry.starts_with('/') {
        eprintln!("{file}> include cannot start with '/' or '\\' characters. {raw}");
        return Ok(false);
    }
    let mut elements: Vec<&str> = Vec::new();
    let full = format!("{}/{entry}", parent_folder(file));
    for element in full.split('/') {
        if element == "." || element.is_empty() {
            continue;
        }
        if element.chars().all(java::is_whitespace) {
            eprintln!("{file}> include path cannot have whitespace-only folders. {raw}");
            return Ok(false);
        }
        if element != ".." {
            elements.push(element);
        } else if elements.pop().is_none() {
            eprintln!("{file}> include cannot go out of bounds with '..' parameters. {raw}");
            return Ok(false);
        }
    }
    let entry = elements.join("/");
    if includes.contains(&entry) {
        *code += &format!("// Duplicate Include, skipped. {line}{nl}");
        return Ok(true);
    }
    includes.push(entry.clone());
    let header = pre_process_shader_file(&format!("{entry}.h"), includes, files, nl);
    // a header that cannot be read is logged, and appended as Java's null
    let header = header.unwrap_or_else(|e| {
        eprintln!("{e}");
        "null".to_string()
    });
    *code += &format!("{nl}// Include begin {line}{nl}{header}{nl}// Include end   {line}{nl}{nl}");
    Ok(true)
}

/// zombie.core.opengl.ShaderUnit.getParentFolder
fn parent_folder(file: &str) -> &str {
    file.rfind('/')
        .or_else(|| file.rfind('\\'))
        .map_or("", |at| &file[..at])
}
