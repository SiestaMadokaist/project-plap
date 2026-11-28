use crate::prompt::{
    base::{Compiled, Params, VarName},
    error::PromptError,
    evaluated::Evaluated,
    template::Template,
};

pub struct Raw {
    content: Template,
    params: Params,
}

impl Raw {
    fn compiled(&self, defaults: Params) -> Result<Compiled, PromptError> {
        // let combined = self.combined(defaults)?;
        let varnames: Vec<VarName> = self.content.varnames().collect();
        let mut result = self.content.clone().0;
        for name in varnames {
            let local = self.params.get(&name);
            let global = defaults.get(&name);
            let value = local
                .or(global)
                .ok_or_else(|| PromptError::MissingVariable(name.clone()));
            let placeholder = format!("#({})", name.0);
            let unwrapped = value?;
            result = result.replace(&placeholder, &unwrapped.0);
        }
        Ok(Compiled(result))
    }
    pub fn evaluated(&self, defaults: Params) -> Result<Evaluated, PromptError> {
        let compiled = self.compiled(defaults)?;
        let evaluated = Evaluated::new(compiled);
        Ok(evaluated)
    }
}
