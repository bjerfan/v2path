// V2Path private session controller. No control port or config file.
package main

import (
	"bufio"
	"errors"
	"fmt"
	"os"

	"github.com/sagernet/sing-box/option"
	"github.com/sagernet/sing-box/protocol/group"
	"github.com/sagernet/sing/common/json"
	"github.com/spf13/cobra"
)

func init() {
	mainCommand.AddCommand(&cobra.Command{
		Use: "v2path", Hidden: true, SilenceUsage: true,
		RunE: func(_ *cobra.Command, _ []string) error {
			lines := bufio.NewScanner(os.Stdin)
			lines.Buffer(nil, 1024*1024)
			if !lines.Scan() {
				return errors.New("missing initial profile")
			}
			options, err := json.UnmarshalExtendedContext[option.Options](globalCtx, lines.Bytes())
			if err != nil {
				return errors.New("invalid initial profile")
			}
			instance, cancel, err := create(options)
			if err != nil {
				return err
			}
			defer cancel()
			defer instance.Close()
			outbound, _ := instance.Outbound().Outbound("vpn-selector")
			selector, ok := outbound.(*group.Selector)
			if !ok {
				return errors.New("missing VPN selector")
			}
			closeProfiles, selectProfile := selector.V2PathSession(instance.Router(), instance.LogFactory().NewLogger("v2path"))
			defer closeProfiles()
			for lines.Scan() {
				if selectProfile(lines.Bytes()) {
					fmt.Println("V2PATH-OK")
				} else {
					fmt.Println("V2PATH-ERROR")
				}
			}
			return lines.Err()
		},
	})
}
