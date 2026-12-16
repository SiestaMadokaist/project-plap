use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::prompt::{
    base::{Compiled, Params, VarName},
    error::PromptError,
    evaluated::Evaluated,
    template::Template,
};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Raw {
    pub content: Template,
    #[serde(default)]
    pub keyword: Template,
    pub params: Params,
}

impl Raw {
    pub fn new(content: Template, keyword: Template) -> Raw {
        Raw {
            content,
            keyword,
            params: HashMap::new(),
        }
    }

    pub fn set_params(&mut self, params: &Params) {
        for key in params.keys() {
            let value = params.get(key).unwrap();
            self.params.insert(key.clone(), value.clone());
        }
    }

    pub fn varnames(&self) -> Result<Vec<VarName>, PromptError> {
        let mut c = self.content.varnames()?;
        let k = self.keyword.varnames()?;
        let _: () = c.extend(k);
        Ok(c)
    }

    fn combined(&self, defaults: Params) -> Result<Params, PromptError> {
        let mut result = HashMap::new();
        let varnames = self.varnames()?;
        for vn in &varnames {
            // an unset local param falls back to the default
            let value = self
                .params
                .get(vn)
                .filter(|v| !v.is_unset())
                .or_else(|| defaults.get(vn).filter(|v| !v.is_unset()))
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

    pub fn compiled_keyword(&self, defaults: Params) -> Result<Compiled, PromptError> {
        let combined = self.combined(defaults)?;
        let result = self.keyword.compile(combined)?;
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
        base::{Params, VarName, VarValue},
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
        let raw = Raw::new(t, Template::default());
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
        let raw = Raw::new(t, Template::default());
        let text = raw.compiled(params)?.0;
        println!("{}", text);
        let index = text.find("lumine, genshin impact,\nflower");
        assert!(index.is_some());
        Ok(())
    }

    fn params(pairs: &[(&str, &str)]) -> HashMap<VarName, VarValue> {
        pairs
            .iter()
            .map(|(k, v)| (VarName(k.to_string()), VarValue(v.to_string())))
            .collect()
    }

    /// evaluates `text` and returns the final prompt
    fn eval(
        text: &str,
        local: &[(&str, &str)],
        defaults: &[(&str, &str)],
    ) -> Result<String, PromptError> {
        let mut raw = Raw::new(Template(text.to_string()), Template::default());
        raw.set_params(&params(local));
        let evaluated = raw.evaluated(params(defaults))?;
        Ok(evaluated.finalized().0.clone())
    }

    #[test]
    fn plain_text_is_unchanged() -> Result<(), PromptError> {
        assert_eq!(eval("happy, smile", &[], &[])?, "happy, smile");
        Ok(())
    }

    #[test]
    fn empty_template_gives_empty_prompt() -> Result<(), PromptError> {
        assert_eq!(eval("", &[], &[])?, "");
        Ok(())
    }

    #[test]
    fn local_param_is_substituted() -> Result<(), PromptError> {
        assert_eq!(eval("a %(x) b", &[("x", "1")], &[])?, "a 1 b");
        Ok(())
    }

    #[test]
    fn default_param_is_substituted() -> Result<(), PromptError> {
        assert_eq!(eval("a %(x) b", &[], &[("x", "1")])?, "a 1 b");
        Ok(())
    }

    #[test]
    fn local_param_overrides_default() -> Result<(), PromptError> {
        let result = eval("%(x)", &[("x", "local")], &[("x", "default")])?;
        assert_eq!(result, "local");
        Ok(())
    }

    #[test]
    fn local_and_default_params_are_combined() -> Result<(), PromptError> {
        let result = eval("%(a) %(b)", &[("a", "1")], &[("b", "2")])?;
        assert_eq!(result, "1 2");
        Ok(())
    }

    #[test]
    fn repeated_variable_is_replaced_everywhere() -> Result<(), PromptError> {
        let result = eval("%(x), %(x)\n%(x)", &[("x", "1")], &[])?;
        assert_eq!(result, "1, 1\n1");
        Ok(())
    }

    #[test]
    fn adjacent_variables_are_replaced() -> Result<(), PromptError> {
        let result = eval("%(a)%(b)", &[("a", "1"), ("b", "2")], &[])?;
        assert_eq!(result, "12");
        Ok(())
    }

    #[test]
    fn empty_value_is_allowed() -> Result<(), PromptError> {
        assert_eq!(eval("a%(x)b", &[("x", "")], &[])?, "ab");
        Ok(())
    }

    #[test]
    fn unset_local_param_falls_back_to_default() -> Result<(), PromptError> {
        let result = eval("%(x)", &[("x", "###")], &[("x", "default")])?;
        assert_eq!(result, "default");
        Ok(())
    }

    #[test]
    fn empty_local_param_overrides_default() -> Result<(), PromptError> {
        assert_eq!(eval("a%(x)b", &[("x", "")], &[("x", "1")])?, "ab");
        Ok(())
    }

    #[test]
    fn unset_param_without_default_is_missing() {
        let result = eval("%(x)", &[("x", "###")], &[]);
        assert!(matches!(result, Err(PromptError::MissingVariable(_))));
    }

    #[test]
    fn unset_default_is_missing() {
        let result = eval("%(x)", &[], &[("x", "###")]);
        assert!(matches!(result, Err(PromptError::MissingVariable(_))));
    }

    #[test]
    fn only_exactly_three_hashes_is_unset() -> Result<(), PromptError> {
        for value in ["##", "####", " ###"] {
            assert_eq!(eval("%(x)", &[("x", value)], &[])?, value);
        }
        Ok(())
    }

    #[test]
    fn unused_params_are_ignored() -> Result<(), PromptError> {
        assert_eq!(eval("a", &[("x", "1")], &[("y", "2")])?, "a");
        Ok(())
    }

    #[test]
    fn non_ascii_text_is_preserved() -> Result<(), PromptError> {
        assert_eq!(eval("猫, %(x), é", &[("x", "犬")], &[])?, "猫, 犬, é");
        Ok(())
    }

    #[test]
    fn missing_variable_is_named_in_error() {
        let result = eval("%(a) %(mc:male)", &[("a", "1")], &[]);
        assert!(matches!(
            result,
            Err(PromptError::MissingVariable(VarName(name))) if name == "mc:male"
        ));
    }

    #[test]
    fn variable_names_are_case_sensitive() {
        let result = eval("%(Name)", &[("name", "1")], &[]);
        assert!(matches!(result, Err(PromptError::MissingVariable(_))));
    }

    #[test]
    fn typo_in_variable_name_is_an_error() {
        let result = eval("%(mc_female)", &[("mc:female", "1")], &[]);
        assert!(result.is_err(), "expected an error, got {result:?}");
    }

    #[test]
    fn invalid_names_is_error() -> Result<(), PromptError> {
        let text = "%() %( x ) %(mc-male)";
        let result = eval(text, &[("x", "1")], &[]);
        assert!(result.is_err());
        assert!(matches!(result, Err(PromptError::InvalidVariable(_))));
        Ok(())
    }

    #[test]
    fn incomplete_placeholder_is_left_as_written() -> Result<(), PromptError> {
        let text = "100% (sure), (smile:1.2), %x, %(x";
        assert_eq!(eval(text, &[("x", "1")], &[])?, text);
        Ok(())
    }

    #[test]
    fn comment_lines_are_removed() -> Result<(), PromptError> {
        assert_eq!(eval("# head\na\n# middle\nb", &[], &[])?, "a\nb");
        Ok(())
    }

    #[test]
    fn variable_in_comment_is_not_required() -> Result<(), PromptError> {
        assert_eq!(eval("# uses %(unused)\na", &[], &[])?, "a");
        Ok(())
    }

    #[test]
    fn new_evaluation_is_not_refined() -> Result<(), PromptError> {
        let raw = Raw::new(Template("a".to_string()), Template::default());
        let evaluated = raw.evaluated(HashMap::new())?;
        assert!(evaluated.refined.is_none());
        assert_eq!(evaluated.original.0, "a");
        Ok(())
    }

    #[test]
    fn a_variable_only_the_keyword_uses_gets_its_value() -> Result<(), PromptError> {
        let mut raw = Raw::new(Template("a fox".into()), Template("%(style)".into()));
        raw.set_params(&Params::from([(
            VarName("style".into()),
            VarValue("ink".into()),
        )]));
        assert_eq!(raw.compiled_keyword(Params::new())?.0, "ink");
        Ok(())
    }

    #[test]
    fn what_was_saved_before_keywords_still_reads() {
        let old = serde_json::json!({"content": "a fox", "params": {}});
        let raw: Raw = serde_json::from_value(old).expect("readable");
        assert_eq!(raw.keyword, Template::default());
    }
}
