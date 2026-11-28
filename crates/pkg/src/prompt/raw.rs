use std::collections::HashMap;

use crate::prompt::{
    base::{Compiled, Params},
    error::PromptError,
    evaluated::Evaluated,
    template::Template,
};

pub struct Raw {
    content: Template,
    params: Params,
}

impl Raw {
    pub fn new(content: Template) -> Raw {
        Raw {
            content,
            params: HashMap::new(),
        }
    }

    pub fn set_params(&mut self, params: Params) {
        for key in params.keys() {
            let value = params.get(key).unwrap();
            self.params.insert(key.clone(), value.clone());
        }
    }

    fn combined(&self, defaults: Params) -> Result<Params, PromptError> {
        let mut result = HashMap::new();
        let varnames = self.content.varnames();
        for vn in &varnames {
            let value = self
                .params
                .get(vn)
                .or_else(|| defaults.get(vn))
                .ok_or_else(|| PromptError::MissingVariable(vn.clone()))?;
            result.insert(vn.clone(), value.clone());
        }
        Ok(result)
    }

    fn compiled(&self, defaults: Params) -> Result<Compiled, PromptError> {
        let combined = self.combined(defaults)?;
        let result = self.content.compile(combined)?;
        Ok(result)
    }

    pub fn evaluated(&self, defaults: Params) -> Result<Evaluated, PromptError> {
        let compiled = self.compiled(defaults)?;
        let evaluated = Evaluated::new(compiled);
        Ok(evaluated)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use crate::prompt::{
        base::{VarName, VarValue},
        error::PromptError,
        raw::Raw,
        template::Template,
    };

    fn get_text() -> String {
        [
            "# Qualifiers (xxx:abc)",
            "masterpiece, best quality, absurdres, high quality",
            "# Background",
            "beach background, parasol, horizon",
            "# Characters",
            "%(mc:female)",
            "# Head",
            "%(body:head)",
        ]
        .join("\n")
    }

    #[test]
    fn test_incomplete() -> Result<(), ()> {
        let text = get_text();
        let t = Template(text);
        let mut params: HashMap<VarName, VarValue> = HashMap::new();
        params.insert(
            VarName("mc:female".to_string()),
            VarValue("lumine, genshin impact".to_string()),
        );
        let raw = Raw::new(t);
        let compiled = raw.compiled(params);
        assert!(compiled.is_err());
        assert!(matches!(compiled, Err(PromptError::MissingVariable(_))));
        Ok(())
    }

    #[test]
    fn test_complete() -> Result<(), PromptError> {
        let text = get_text();
        let t = Template(text);
        let mut params: HashMap<VarName, VarValue> = HashMap::new();
        params.insert(
            VarName("mc:female".to_string()),
            VarValue("lumine, genshin impact,".to_string()),
        );
        params.insert(
            VarName("body:head".to_string()),
            VarValue("flower hair accessory, blonde hair,".to_string()),
        );
        let raw = Raw::new(t);
        let text = raw.compiled(params)?.0;
        println!("{}", text);
        let index = text.find("lumine, genshin impact,\nflower");
        assert!(index.is_some());
        Ok(())
    }
}
