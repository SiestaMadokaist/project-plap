use serde::{Deserialize, Serialize};

use crate::prompt::{
    base::{Compiled, Params, VarName},
    error::PromptError,
};

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq, Hash)]
pub struct Template(pub String);
impl Template {
    /**
     * remove every comments
     * line that starts with "#" is a comment
     */
    pub fn cleaned(&self) -> String {
        let lines = self.0.split("\n");
        let mut v: Vec<&str> = vec![];
        for line in lines {
            if line.starts_with("#") {
                continue;
            }
            v.push(line);
        }
        v.join("\n")
    }

    pub fn compile(&self, params: Params) -> Result<Compiled, PromptError> {
        let varnames: Vec<VarName> = self.varnames();
        let mut result = self.cleaned();
        for name in varnames {
            let local = params.get(&name);
            let value = local.ok_or_else(|| PromptError::MissingVariable(name.clone()));
            let placeholder = format!("%({})", name.0);
            let unwrapped = value?;
            result = result.replace(&placeholder, &unwrapped.0);
        }
        Ok(Compiled(result))
    }

    /**
     * returns every %(name) found here, where name is alphanumeric + ':'
     */
    pub(crate) fn varnames(&self) -> Vec<VarName> {
        let cleaned = self.cleaned();
        cleaned
            .split("%(")
            .skip(1) // text before the first "#("
            .filter_map(|segment| segment.split_once(')'))
            .map(|(name, _)| name)
            .filter(|name| {
                !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == ':')
            })
            .map(|x| VarName(x.to_string()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::prompt::template::Template;
    #[test]
    fn test_simple() -> Result<(), ()> {
        let text = "hello %(mc:female), your %(outfit:upper) looks dazzling";
        let template = Template(text.into());
        let keys = template.varnames();
        assert_eq!(keys[0].0, "mc:female");
        assert_eq!(keys[1].0, "outfit:upper");
        Ok(())
    }

    #[test]
    fn test_multiline() -> Result<(), ()> {
        let text = [
            "# Qualifiers (xxx:abc)",
            "masterpiece, best quality, absurdres, high quality",
            "# Background",
            "beach background, parasol, horizon",
            "# Characters",
            "%(mc:female) %(xxx:123)",
            "# Head",
            "%(body:head)",
        ]
        .join("\n");
        let template = Template(text);
        let cleaned = template.cleaned();
        assert!(cleaned.find("Qualifiers").is_none());
        let keys = template.varnames();
        assert_eq!(keys[0].0, "mc:female");
        assert_eq!(keys[1].0, "xxx:123");
        assert_eq!(keys[2].0, "body:head");
        Ok(())
    }
}
