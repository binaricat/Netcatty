"use strict";

const CANCELLED = { outcome: "cancelled" };
const isText = (text, max) => typeof text === "string" && text.trim().length > 0 && text.length <= max;

async function replyToGrokQuestion(params, requestForm) {
  const questions = params?.questions;
  if (!requestForm || !Array.isArray(questions) || !questions.length || questions.length > 8) return CANCELLED;
  const properties = {};
  const titles = new Set();
  for (const [index, item] of questions.entries()) {
    if (!isText(item?.question, 2_000) || titles.has(item.question)) return CANCELLED;
    titles.add(item.question);
    const options = item.options ?? [];
    if (!Array.isArray(options) || options.length > 16
      || options.some(option => !isText(option?.label, 500) || (option.description != null
        && (typeof option.description !== "string" || option.description.length > 1_000)))
      || new Set(options.map(option => option.label)).size !== options.length) return CANCELLED;
    const oneOf = options.map(({ label, description }, key) => ({
      const: String(key),
      title: description ? `${label} - ${description}` : label,
    }));
    const title = item.question;
    properties[`q${index}`] = !options.length
      ? { type: "string", title, minLength: 1, maxLength: 2_000 }
      : item.multiSelect === true
        ? { type: "array", title, minItems: 1, items: { oneOf } }
        : { type: "string", title, oneOf };
  }

  const content = await requestForm({
    source: "grok",
    requestedSchema: { type: "object", properties, required: Object.keys(properties) },
  }, (raw) => mapGrokQuestionAnswers(questions, raw, true).outcome === "accepted");
  return mapGrokQuestionAnswers(questions, content, false);
}

function mapGrokQuestionAnswers(questions, content, validateRawLength) {
  if (!content || typeof content !== "object" || Array.isArray(content)) return CANCELLED;
  const answers = Object.create(null);
  const annotations = Object.create(null);
  for (const [index, { question, options = [], multiSelect }] of questions.entries()) {
    const value = content[`q${index}`];
    if (!options?.length) {
      if (typeof value !== "string" || !value.trim()
        || (validateRawLength && value.trim().length > 2_000)) return CANCELLED;
      answers[question] = ["Other"];
      annotations[question] = { notes: value.trim() };
      continue;
    }
    const keys = multiSelect === true ? value : [value];
    if (!Array.isArray(keys) || !keys.length || new Set(keys).size !== keys.length
      || keys.some(key => typeof key !== "string" || !/^(0|[1-9][0-9]*)$/.test(key)
        || !Object.hasOwn(options, Number(key)))) return CANCELLED;
    answers[question] = keys.map(key => options[Number(key)].label);
  }
  return {
    outcome: "accepted",
    answers: { ...answers },
    ...(Object.keys(annotations).length ? { annotations: { ...annotations } } : {}),
  };
}

module.exports = { replyToGrokQuestion };
