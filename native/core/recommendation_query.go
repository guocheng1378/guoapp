package core

import (
	"errors"
	"strings"
)

// recommendationQuery 是推荐查询的通用参数：站源实现已由在线 JS 模块提供，
// 核心层只保留分类校验与游标透传。
type recommendationQuery struct {
	Genre string `json:"genre"`
}

func (query recommendationQuery) validate() error {
	if strings.TrimSpace(query.Genre) == "" {
		return errors.New("推荐分类无效，请重新获取")
	}
	return nil
}
