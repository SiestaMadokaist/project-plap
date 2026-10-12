interface Preset {
    name: string;
    params: Params;
}

type Option<X> = undefined | X;
type VarName = string & { _?: 'varname' };
type VarValue = string & { _?: 'varvalue' };
type PublicURL = string & { _?: 'url' };
type Template = string & { _?: 'raw' };
type Compiled = string & { _?: 'compiled' };
// type Refined = string & { _?: 'refined' };

type Params = Map<VarName, VarValue>;
interface Evaluated {
    original: Compiled,
    refined: Option<Compiled>,
    // return original unless refined is defined
    finalized(): Compiled;
}

interface Raw {
    text: Template;
    params: Params;
    evaluated(default_args: Params): Evaluated;
}

// --- probably go to domain

interface PromptImage {
    workflow_id: string,
    type: 'image';
    height: number,
    width: number,
    step: number,
    checkpoint: string,
    iter: number; // how many times generated.
}

interface PromptVideo {
    workflow_id: string,
    frame0: PublicURL,
    type: 'video',
}

type PromptArgs = PromptImage | PromptVideo;

interface Draft<T extends PromptArgs> {
    raw: Raw
    evaluated: Option<Evaluated>,
    args: T,
}

interface Prepared<T extends PromptArgs> {
    evaluated: Evaluated,
    args: T,
}

interface StoryBoard<T extends PromptArgs> {
    id: string;
    shots: Draft<T>[];
    default_args: Map<VarName, VarValue>,
    apply(preset: Preset, range: { from: number, to: number }): StoryBoard<T>
}

interface QueuedTasks<T extends PromptArgs> {
    id: string;
    shots: Prepared<T>[];
}