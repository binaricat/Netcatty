"use strict";

const { requestStructuredQuestion } = require("./structuredQuestion.cjs");
const replyToGrokQuestion = (params, requestForm) =>
  requestStructuredQuestion(params?.questions, requestForm, "grok");

module.exports = { replyToGrokQuestion };
