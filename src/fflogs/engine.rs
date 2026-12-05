use std::sync::Once;

macro_rules! exception {
    ($tc:expr) => {{
        let tc = $tc;
        match tc.exception() {
            None => String::from("unknown error"),
            Some(e) => {
                let text = e.to_rust_string_lossy(tc);
                match tc.stack_trace().map(|s| s.to_rust_string_lossy(tc)) {
                    Some(stack) if !stack.is_empty() => stack,
                    _ => text,
                }
            }
        }
    }};
}

pub struct Fights {
    pub master: String,
    pub fights: String,
    pub fight_count: u64,
    pub start_time: serde_json::Value,
    pub end_time: serde_json::Value,
    pub mythic: serde_json::Value,
}

pub struct Engine {
    isolate: v8::OwnedIsolate,
    context: v8::Global<v8::Context>,
}

fn init_v8() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        let platform = v8::new_default_platform(0, false).make_shared();
        v8::V8::initialize_platform(platform);
        v8::V8::initialize();
    });
}

impl Engine {
    pub fn new(parser_script: &str) -> Result<Engine, String> {
        init_v8();
        let mut isolate = v8::Isolate::new(v8::CreateParams::default());

        let context = {
            v8::scope!(let scope, &mut isolate);
            let context = v8::Context::new(scope, Default::default());
            v8::Global::new(scope, context)
        };

        let mut engine = Engine { isolate, context };
        engine.run(include_str!("glue.js"), "glue.js")?;
        engine.run(parser_script, "parser-ff.js")?;
        engine.run(include_str!("calls.js"), "calls.js")?;
        engine.reset()?;
        Ok(engine)
    }

    fn run(&mut self, source: &str, name: &str) -> Result<(), String> {
        v8::scope!(let scope, &mut self.isolate);
        let context = v8::Local::new(scope, &self.context);
        let scope = &mut v8::ContextScope::new(scope, context);
        v8::tc_scope!(let tc, scope);

        let code = v8::String::new(tc, source).ok_or("script too large")?;
        let origin_name = v8::String::new(tc, name).unwrap();
        let origin = v8::ScriptOrigin::new(
            tc,
            origin_name.into(),
            0,
            0,
            false,
            0,
            None,
            false,
            false,
            false,
            None,
        );

        let Some(script) = v8::Script::compile(tc, code, Some(&origin)) else {
            return Err(format!("{name}: {}", exception!(tc)));
        };

        if script.run(tc).is_none() {
            return Err(format!("{name}: {}", exception!(tc)));
        }

        Ok(())
    }

    fn call(&mut self, name: &str, args: &[Arg]) -> Result<String, String> {
        v8::scope!(let scope, &mut self.isolate);
        let context = v8::Local::new(scope, &self.context);
        let scope = &mut v8::ContextScope::new(scope, context);
        v8::tc_scope!(let tc, scope);

        let global = context.global(tc);
        let key = v8::String::new(tc, name).unwrap();
        let function = global
            .get(tc, key.into())
            .and_then(|function| v8::Local::<v8::Function>::try_from(function).ok())
            .ok_or_else(|| format!("{name} is missing"))?;

        let mut values = Vec::with_capacity(args.len());

        for arg in args {
            values.push(match arg {
                Arg::Str(text) => v8::String::new(tc, text)
                    .ok_or("argument too large")?
                    .into(),
                Arg::Num(number) => v8::Number::new(tc, *number).into(),
                Arg::Bool(flag) => v8::Boolean::new(tc, *flag).into(),
            });
        }

        let Some(result) = function.call(tc, global.into(), &values) else {
            return Err(format!("{name}: {}", exception!(tc)));
        };

        if result.is_undefined() {
            return Ok(String::new());
        }

        Ok(result.to_rust_string_lossy(tc))
    }

    pub fn reset(&mut self) -> Result<(), String> {
        self.call("uctReset", &[]).map(drop)
    }

    pub fn parse_lines(
        &mut self,
        text: &str,
        region: u32,
        file_path: &str,
        position: u64,
    ) -> Result<u64, String> {
        let result = self.call(
            "uctParseLines",
            &[
                Arg::Str(text),
                Arg::Num(region as f64),
                Arg::Str(file_path),
                Arg::Num(position as f64),
            ],
        )?;

        let value: serde_json::Value = serde_json::from_str(&result).unwrap_or_default();
        Ok(value["skipped"].as_u64().unwrap_or(0))
    }

    pub fn collect(&mut self, end_of_file: bool) -> Result<Option<Fights>, String> {
        let json = self.call("uctCollect", &[Arg::Bool(end_of_file)])?;

        if json.is_empty() {
            return Ok(None);
        }

        let mut value: serde_json::Value =
            serde_json::from_str(&json).map_err(|error| format!("parser output: {error}"))?;
        let mut take = |key: &str| value[key].take();

        Ok(Some(Fights {
            master: take("master").as_str().unwrap_or_default().to_string(),
            fights: take("fights").as_str().unwrap_or_default().to_string(),
            fight_count: take("fightCount").as_u64().unwrap_or(0),
            start_time: take("startTime"),
            end_time: take("endTime"),
            mythic: take("mythic"),
        }))
    }
}

enum Arg<'a> {
    Str(&'a str),
    Num(f64),
    Bool(bool),
}
