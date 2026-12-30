use std::{collections::HashSet, error::Error, path::Path, rc::Rc};

use boa_engine::{Context, JsError, JsNativeError, Module, Source, builtins::promise::PromiseState, module::SimpleModuleLoader, vm::RuntimeLimits};
use boa_runtime::{RuntimeExtension, extensions::{Base64Extension, ConsoleExtension, UrlExtension}};
use ext_php_rs::{builders::ModuleBuilder, exception::{PhpException, PhpResult}, php_function, php_module, wrap_function, zend::{ModuleGlobal, ModuleGlobals}};

fn exec_eval_js(file_path: &String, code_to_eval: &String) -> Result<String, Box<dyn Error>>
{
    let globals = unsafe { GLOBALS.get_mut() };
    if globals.context.is_none() {
        let root_dir = Path::new("/");
        let loader = Rc::new(SimpleModuleLoader::new(root_dir)?);

        let mut context = Context::builder().module_loader(loader.clone()).build()?;

        let mut limits = RuntimeLimits::default();
        limits.set_stack_size_limit(usize::MAX);
        context.set_runtime_limits(limits);

        (
            ConsoleExtension::default(),
            Base64Extension,
            UrlExtension,
        ).register(None, &mut context)?;

        globals.context = Some(context);
    }
    let context = globals.context.as_mut().unwrap();
    let loaded_modules = &mut globals.loaded_modules;

    if !loaded_modules.contains(file_path) {
        exec_js_file(context, file_path)?;
        loaded_modules.insert(file_path.clone());
    }

    return eval_js_code(context, code_to_eval);
}

fn exec_js_file(context: &mut Context, file_path: &String) -> Result<(), Box<dyn Error>>
{
    let source = Source::from_filepath(Path::new(file_path))?;
    let module = Module::parse(source, None, context)?;

    let promise = module.load_link_evaluate(context);

    context.run_jobs()?;

    return match promise.state() {
        PromiseState::Fulfilled(_) => {
            Ok(())
        },
        PromiseState::Rejected(err) => {
            Err(JsError::from_opaque(err).into())
        },
        PromiseState::Pending => {
            Err(JsNativeError::error()
                .with_message("Module evaluation did not finish")
                .into())
        },
    };
}

fn eval_js_code(context: &mut Context, code_to_eval: &String) -> Result<String, Box<dyn Error>>
{
    let eval_ok = context.eval(Source::from_bytes(&code_to_eval))?;

    if !eval_ok.is_promise() {
        return Ok(eval_ok.to_string(context)?.to_std_string_escaped());
    }

    context.run_jobs()?;

    let promise = eval_ok.as_promise().unwrap();
    return match promise.state() {
        PromiseState::Fulfilled(resolved_value) => {
            Ok(resolved_value.to_string(context)?.to_std_string_escaped())
        },
        PromiseState::Rejected(err) => {
            Err(JsError::from_opaque(err).into())
        },
        PromiseState::Pending => {
            Err(JsNativeError::error()
                .with_message("Module evaluation did not finish")
                .into())
        }
    };
}

#[php_function]
#[php(name="exec_eval_js")]
pub fn php_exec_eval_js(file_path: String, code_to_eval: String) -> PhpResult<String>
{
    let exec_res = exec_eval_js(&file_path, &code_to_eval);
    return match exec_res {
        Err(e) => Err(PhpException::from_message(e.to_string())),
        Ok(str_ok) => PhpResult::Ok(str_ok),
    };
}

#[derive(Default)]
struct ExtensionState {
    context: Option<Context>,
    loaded_modules: HashSet<String>,
}

impl ModuleGlobal for ExtensionState {
    fn ginit(&mut self) {
        self.loaded_modules = HashSet::new();
    }
    fn gshutdown(&mut self) {
        self.context.take();
    }
}

static GLOBALS: ModuleGlobals<ExtensionState> = ModuleGlobals::new();

#[php_module]
pub fn get_module(module: ModuleBuilder) -> ModuleBuilder {
    return module
        .globals(&GLOBALS)
        .name("boa")
        .function(wrap_function!(php_exec_eval_js))
    ;
}
